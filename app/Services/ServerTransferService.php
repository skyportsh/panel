<?php

namespace App\Services;

use App\Jobs\CleanupTransferSource;
use App\Models\Allocation;
use App\Models\Node;
use App\Models\Server;
use App\Models\ServerTransfer;
use Illuminate\Http\Client\Response;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Http;
use Throwable;

class ServerTransferService
{
    public function __construct(
        private ServerConfigurationService $serverConfigurationService,
        private ServerRemoteUpdateService $serverRemoteUpdateService,
    ) {}

    public function initiate(Server $server, int $targetNodeId, int $targetAllocationId): ServerTransfer
    {
        $transfer = DB::transaction(function () use ($server, $targetNodeId, $targetAllocationId): ServerTransfer {
            $lockedServer = Server::query()->lockForUpdate()->findOrFail($server->id);

            abort_if(
                $lockedServer->status === 'installing',
                422,
                'Cannot transfer a server while it is installing.',
            );

            abort_if(
                $lockedServer->status === 'transferring',
                422,
                'This server is already being transferred.',
            );

            $hasActiveTransfer = ServerTransfer::query()
                ->where('server_id', $lockedServer->id)
                ->whereIn('status', ServerTransfer::ACTIVE_STATUSES)
                ->exists();

            abort_if(
                $hasActiveTransfer,
                422,
                'This server already has an active transfer.',
            );

            abort_if(
                $targetNodeId === $lockedServer->node_id,
                422,
                'The target node must be different from the current node.',
            );

            $targetNode = Node::query()->with('credential')->findOrFail($targetNodeId);

            abort_if(
                ! $targetNode->isOnline(),
                422,
                'The target node is not online.',
            );

            abort_if(
                ! $targetNode->daemon_uuid || ! $targetNode->credential?->daemon_callback_token,
                422,
                'The target node is not configured for daemon communication.',
            );

            $previousCopyPending = ServerTransfer::query()
                ->where('server_id', $lockedServer->id)
                ->where('source_node_id', $targetNodeId)
                ->where('status', 'completed')
                ->whereNull('source_cleaned_at')
                ->exists();

            abort_if(
                $previousCopyPending,
                422,
                'The previous copy of this server is still being removed from the target node. Try again once that cleanup has finished.',
            );

            $targetAllocation = Allocation::query()->lockForUpdate()->findOrFail($targetAllocationId);
            $unavailabilityReason = $targetAllocation->unavailabilityReason($targetNodeId);

            abort_if($unavailabilityReason !== null, 422, (string) $unavailabilityReason);

            $transfer = ServerTransfer::query()->create([
                'server_id' => $lockedServer->id,
                'source_node_id' => $lockedServer->node_id,
                'target_node_id' => $targetNodeId,
                'target_allocation_id' => $targetAllocationId,
                'status' => 'archiving',
                'progress' => 0,
            ]);

            $lockedServer->update(['status' => 'transferring']);

            return $transfer;
        });

        if (! $this->isTransferStillActive($transfer)) {
            return $transfer->fresh() ?? $transfer;
        }

        $server->refresh()->loadMissing('node.credential');

        // Tell the source daemon to archive the server volume.
        if ($this->notifySourceDaemon($server, $transfer) && ! $this->isTransferStillActive($transfer)) {
            $this->notifyNodeCancel($transfer, 'sourceNode');
        }

        return $transfer->fresh() ?? $transfer;
    }

    public function cancel(ServerTransfer $transfer): bool
    {
        $result = DB::transaction(function () use ($transfer): ?array {
            $lockedTransfer = ServerTransfer::query()->lockForUpdate()->find($transfer->id);

            if (! $lockedTransfer || ! $lockedTransfer->isActive()) {
                return null;
            }

            $server = Server::query()->lockForUpdate()->find($lockedTransfer->server_id);

            $lockedTransfer->update([
                'status' => 'cancelled',
                'error' => 'Transfer was cancelled by an administrator.',
            ]);

            if ($server && $server->status === 'transferring') {
                $server->update(['status' => 'offline']);
            }

            return ['server' => $server];
        });

        if ($result === null) {
            return false;
        }

        $transfer->refresh();

        $this->cancelNodes($transfer);

        return true;
    }

    public function handleProgress(ServerTransfer $transfer, array $payload): void
    {
        $status = $payload['transfer_status'] ?? null;

        if ($status === 'completed') {
            $this->finalizeTransfer($transfer, $payload);

            return;
        }

        $outcome = DB::transaction(function () use ($transfer, $payload, $status): array {
            $lockedTransfer = ServerTransfer::query()->lockForUpdate()->find($transfer->id);

            if (! $lockedTransfer || ! $lockedTransfer->isActive()) {
                return ['updated' => false, 'orchestrate' => false];
            }

            if ($this->isStaleProgress($lockedTransfer, $status, $payload)) {
                return ['updated' => false, 'orchestrate' => false];
            }

            $update = $this->progressUpdateAttributes($payload);
            $shouldOrchestrate = $status === 'transferring' && $lockedTransfer->target_prepared_at === null;

            if (! empty($update)) {
                $lockedTransfer->update($update);
            }

            if ($status === 'failed') {
                $server = Server::query()->lockForUpdate()->find($lockedTransfer->server_id);
                $this->restoreTransferringServerOffline($server);
            }

            return ['updated' => true, 'orchestrate' => $shouldOrchestrate];
        });

        if (! $outcome['updated']) {
            return;
        }

        $transfer->refresh();

        if ($outcome['orchestrate']) {
            $this->initiateTransferToTarget($transfer);
        }
    }

    /**
     * @param  array<string, mixed>  $payload
     */
    private function finalizeTransfer(ServerTransfer $transfer, array $payload = []): void
    {
        /** @var array{server: ?Server, mutated: bool, cleanup_target: bool} $result */
        $result = DB::transaction(function () use ($transfer, $payload): array {
            $lockedTransfer = ServerTransfer::query()->lockForUpdate()->find($transfer->id);

            if (! $lockedTransfer || ! $lockedTransfer->isActive()) {
                return ['server' => null, 'mutated' => false, 'cleanup_target' => false];
            }

            $server = Server::query()->lockForUpdate()->find($lockedTransfer->server_id);
            $targetAllocation = Allocation::query()->lockForUpdate()->find($lockedTransfer->target_allocation_id);

            $fail = function (string $error) use ($lockedTransfer, $server): array {
                $this->failLockedTransfer($lockedTransfer, $server, $error);

                return [
                    'server' => null,
                    'mutated' => true,
                    'cleanup_target' => $lockedTransfer->target_prepared_at !== null,
                ];
            };

            if (! $server || ! $targetAllocation) {
                return $fail('Target allocation no longer exists.');
            }

            if ($targetAllocation->node_id !== $lockedTransfer->target_node_id) {
                return $fail('Target allocation does not belong to the target node.');
            }

            if ($server->node_id !== $lockedTransfer->source_node_id) {
                return $fail('Server is no longer on the source node.');
            }

            if ($targetAllocation->isAssignedToAnotherServer($server->id)) {
                return $fail('Target allocation is already assigned to another server.');
            }

            $transferUpdate = $this->progressUpdateAttributes($payload);
            $transferUpdate['status'] = 'completed';
            $transferUpdate['progress'] = 100;
            $transferUpdate['bytes_per_second'] = null;
            $transferUpdate['error'] = null;

            if ($lockedTransfer->bytes_total !== null) {
                $transferUpdate['bytes_done'] = $lockedTransfer->bytes_total;
            }

            $lockedTransfer->update($transferUpdate);

            $server->update([
                'node_id' => $lockedTransfer->target_node_id,
                'allocation_id' => $lockedTransfer->target_allocation_id,
                'status' => 'offline',
            ]);

            $targetAllocation->update(['server_id' => $server->id]);

            Allocation::query()
                ->where('server_id', $server->id)
                ->where('id', '!=', $lockedTransfer->target_allocation_id)
                ->update(['server_id' => null]);

            return ['server' => $server, 'mutated' => true, 'cleanup_target' => false];
        });

        if ($result['mutated']) {
            $transfer->refresh();
        }

        if ($result['cleanup_target']) {
            $this->notifyNodeCancel($transfer, 'targetNode');

            return;
        }

        $server = $result['server'];

        if (! $server) {
            return;
        }

        $server->refresh()->loadMissing(['allocation', 'cargo', 'node.credential', 'user']);

        $this->pushToTargetDaemon($server);

        CleanupTransferSource::dispatch($transfer->id);
    }

    /**
     * Deletes a transferred server and its files from the node it left.
     * Returns true once nothing is left to do, false to retry later.
     *
     * The decision is taken under row locks; a transfer back to the source
     * node cannot start while this cleanup is pending (see initiate()).
     */
    public function cleanupSource(ServerTransfer $transfer): bool
    {
        $decision = DB::transaction(function () use ($transfer): string {
            $lockedTransfer = ServerTransfer::query()->lockForUpdate()->find($transfer->id);

            if (! $lockedTransfer || $lockedTransfer->status !== 'completed' || $lockedTransfer->source_cleaned_at !== null) {
                return 'done';
            }

            $server = Server::query()->lockForUpdate()->find($lockedTransfer->server_id);

            if ($server && $server->node_id === $lockedTransfer->source_node_id) {
                $lockedTransfer->update([
                    'source_cleaned_at' => now(),
                    'source_cleanup_outcome' => ServerTransfer::CLEANUP_KEPT,
                    'source_cleanup_error' => null,
                ]);

                return 'done';
            }

            $returningTransferIsActive = ServerTransfer::query()
                ->where('server_id', $lockedTransfer->server_id)
                ->where('id', '>', $lockedTransfer->id)
                ->where('target_node_id', $lockedTransfer->source_node_id)
                ->whereIn('status', ServerTransfer::ACTIVE_STATUSES)
                ->exists();

            return $returningTransferIsActive ? 'wait' : 'purge';
        });

        $transfer->refresh();

        if ($decision !== 'purge') {
            return $decision === 'done';
        }

        $error = $this->purgeFromSourceNode($transfer->sourceNode()->firstOrFail(), $transfer->server_id);

        if ($error === null) {
            $transfer->update([
                'source_cleaned_at' => now(),
                'source_cleanup_outcome' => ServerTransfer::CLEANUP_REMOVED,
                'source_cleanup_error' => null,
            ]);

            return true;
        }

        $transfer->increment('source_cleanup_attempts', 1, ['source_cleanup_error' => $error]);

        return false;
    }

    /**
     * The source node always exists here: deleting a node cascades to its transfers.
     *
     * @return string|null why the purge failed, or null once the node holds nothing of the server
     */
    private function purgeFromSourceNode(Node $sourceNode, int $serverId): ?string
    {
        try {
            $response = $this->serverRemoteUpdateService->deleteFromNode($sourceNode, $serverId);
        } catch (Throwable) {
            return 'Could not reach the source node.';
        }

        if (! $response) {
            return 'The source node is not configured for daemon communication.';
        }

        if (! $response->successful()) {
            return $this->extractDaemonErrorMessage(
                $response,
                sprintf('The source node returned HTTP %d.', $response->status()),
            );
        }

        if (! ServerRemoteUpdateService::volumeWasPurged($response)) {
            return 'The source node runs an older skyportd that keeps server files on deletion. Update skyportd there; the cleanup is retried automatically.';
        }

        return null;
    }

    /**
     * Progress callbacks may race each other, so an update that would move the
     * transfer back to an earlier phase or a lower percentage is discarded.
     *
     * @param  array<string, mixed>  $payload
     */
    private function isStaleProgress(ServerTransfer $transfer, ?string $status, array $payload): bool
    {
        $incomingRank = ServerTransfer::phaseRank($status);
        $currentRank = ServerTransfer::phaseRank($transfer->status);

        if ($incomingRank === null || $currentRank === null) {
            return false;
        }

        if ($incomingRank !== $currentRank) {
            return $incomingRank < $currentRank;
        }

        return isset($payload['transfer_progress'])
            && (int) $payload['transfer_progress'] < (int) $transfer->progress;
    }

    /**
     * @param  array<string, mixed>  $payload
     * @return array<string, mixed>
     */
    private function progressUpdateAttributes(array $payload): array
    {
        $update = [];
        $status = $payload['transfer_status'] ?? null;

        if ($status !== null) {
            $update['status'] = $status;
        }

        if (isset($payload['transfer_progress']) && $status !== 'failed') {
            $update['progress'] = min(100, max(0, (int) $payload['transfer_progress']));
        }

        foreach ([
            'transfer_bytes_done' => 'bytes_done',
            'transfer_bytes_total' => 'bytes_total',
            'transfer_bytes_per_second' => 'bytes_per_second',
        ] as $key => $column) {
            if (isset($payload[$key])) {
                $update[$column] = max(0, (int) $payload[$key]);
            }
        }

        if (isset($payload['transfer_archive_size'])) {
            $update['archive_size_bytes'] = (int) $payload['transfer_archive_size'];
        }

        if (isset($payload['transfer_archive_sha256']) && is_string($payload['transfer_archive_sha256'])) {
            $update['archive_sha256'] = strtolower($payload['transfer_archive_sha256']);
        }

        if (isset($payload['transfer_error'])) {
            $update['error'] = $payload['transfer_error'];
        }

        return $update;
    }

    private function notifySourceDaemon(Server $server, ServerTransfer $transfer): bool
    {
        $server->loadMissing('node.credential');
        $sourceNode = $server->node;

        if (! $sourceNode) {
            $this->failActiveTransfer($transfer, 'Source node no longer exists.');

            return false;
        }

        try {
            $response = $this->postTransferAction($sourceNode, $server->id, [
                'action' => 'archive',
                'transfer_id' => $transfer->id,
            ]);

            if (! $response || ! $response->successful()) {
                $message = $this->extractDaemonErrorMessage(
                    $response,
                    'Could not reach the source daemon.',
                );
                $this->failActiveTransfer($transfer, $message);

                return false;
            }

            return true;
        } catch (Throwable) {
            $this->failActiveTransfer($transfer, 'Could not reach the source daemon.');

            return false;
        }
    }

    private function notifyNodeCancel(ServerTransfer $transfer, string $relation): void
    {
        $node = match ($relation) {
            'sourceNode' => $transfer->sourceNode()->with('credential')->first(),
            'targetNode' => $transfer->targetNode()->with('credential')->first(),
            default => null,
        };

        if (! $node) {
            return;
        }

        try {
            $this->postTransferAction($node, $transfer->server_id, [
                'action' => 'cancel',
                'transfer_id' => $transfer->id,
            ]);
        } catch (Throwable) {
            // Best effort.
        }
    }

    private function initiateTransferToTarget(ServerTransfer $transfer): void
    {
        /** @var array{ready: bool, cleanup_source: bool, transfer?: ServerTransfer, server?: Server, sourceNode?: Node, targetNode?: Node, targetAllocation?: Allocation} $plan */
        $plan = DB::transaction(function () use ($transfer): array {
            $lockedTransfer = ServerTransfer::query()->lockForUpdate()->find($transfer->id);

            if (! $lockedTransfer || ! $lockedTransfer->isActive() || $lockedTransfer->target_prepared_at !== null) {
                return ['ready' => false, 'cleanup_source' => false];
            }

            $server = Server::query()->lockForUpdate()->find($lockedTransfer->server_id);
            $targetNode = Node::query()->with('credential')->find($lockedTransfer->target_node_id);
            $sourceNode = Node::query()->with('credential')->find($lockedTransfer->source_node_id);
            $targetAllocation = Allocation::query()->lockForUpdate()->find($lockedTransfer->target_allocation_id);

            $fail = function (string $error) use ($lockedTransfer, $server): array {
                $this->failLockedTransfer($lockedTransfer, $server, $error);

                return ['ready' => false, 'cleanup_source' => true];
            };

            if (! $server || $server->node_id !== $lockedTransfer->source_node_id) {
                return $fail('Server is no longer on the source node.');
            }

            if ($server->status !== 'transferring') {
                return $fail('Server is no longer in transferring state.');
            }

            if (! $sourceNode || ! $sourceNode->daemon_uuid || ! $sourceNode->credential?->daemon_callback_token) {
                return $fail('Source node is not configured for daemon communication.');
            }

            if (! $targetNode || ! $targetNode->isOnline()) {
                return $fail('The target node is not online.');
            }

            if (! $targetNode->daemon_uuid || ! $targetNode->credential?->daemon_callback_token) {
                return $fail('Target node is not configured for daemon communication.');
            }

            if (! $targetAllocation) {
                return $fail('Target allocation is no longer valid for the target node.');
            }

            $unavailabilityReason = $targetAllocation->unavailabilityReason($targetNode->id, $server->id);

            if ($unavailabilityReason !== null) {
                return $fail($unavailabilityReason);
            }

            $sha256 = $lockedTransfer->archive_sha256;
            if (! is_string($sha256) || preg_match('/^[0-9a-f]{64}$/', $sha256) !== 1) {
                return $fail('Transfer archive checksum is missing or invalid.');
            }

            $lockedTransfer->update(['target_prepared_at' => now()]);

            return [
                'ready' => true,
                'cleanup_source' => false,
                'transfer' => $lockedTransfer,
                'server' => $server,
                'sourceNode' => $sourceNode,
                'targetNode' => $targetNode,
                'targetAllocation' => $targetAllocation,
            ];
        });

        $transfer->refresh();

        if (! $plan['ready']) {
            if ($plan['cleanup_source']) {
                $this->notifyNodeCancel($transfer, 'sourceNode');
            }

            return;
        }

        $server = $plan['server'];
        $sourceNode = $plan['sourceNode'];
        $targetNode = $plan['targetNode'];
        $targetAllocation = $plan['targetAllocation'];
        $lockedTransfer = $plan['transfer'];

        $targetServer = clone $server;
        $targetServer->node_id = $targetNode->id;
        $targetServer->allocation_id = $targetAllocation->id;
        $targetServer->status = 'offline';
        $targetServer->setRelation('node', $targetNode);
        $targetServer->setRelation('allocation', $targetAllocation);

        $serverPayload = $this->serverConfigurationService->payload($targetServer);
        $transferToken = bin2hex(random_bytes(32));

        if (! $this->isTransferStillActive($transfer)) {
            return;
        }

        try {
            $prepareResponse = $this->postTransferAction($targetNode, $server->id, [
                'action' => 'prepare',
                'transfer_id' => $lockedTransfer->id,
                'transfer_token' => $transferToken,
                'token_ttl_seconds' => 3600,
                'expected_size' => (int) ($lockedTransfer->archive_size_bytes ?? 0),
                'archive_sha256' => $lockedTransfer->archive_sha256,
                'server' => $serverPayload,
            ], 15);

            if (! $prepareResponse || ! $prepareResponse->successful()) {
                $this->abortOrchestration(
                    $transfer,
                    $this->extractDaemonErrorMessage($prepareResponse, 'Target daemon rejected transfer preparation.'),
                );

                return;
            }
        } catch (Throwable) {
            $this->abortOrchestration($transfer, 'Could not reach the target daemon to prepare the transfer.');

            return;
        }

        if (! $this->isTransferStillActive($transfer)) {
            $this->cancelNodes($transfer, ['targetNode', 'sourceNode']);

            return;
        }

        try {
            $receiveUrl = $targetNode->daemonUrl(
                sprintf('/api/daemon/servers/%d/transfer/receive', $server->id),
            );

            $pushResponse = $this->postTransferAction($sourceNode, $server->id, [
                'action' => 'push',
                'transfer_id' => $lockedTransfer->id,
                'target_url' => $receiveUrl,
                'transfer_token' => $transferToken,
                'target_protocol_version' => (int) config('app.protocol_version'),
            ], 15);

            if (! $pushResponse || ! $pushResponse->successful()) {
                $this->abortOrchestration(
                    $transfer,
                    $this->extractDaemonErrorMessage($pushResponse, 'Source daemon rejected the transfer push.'),
                );

                return;
            }
        } catch (Throwable) {
            $this->abortOrchestration($transfer, 'Could not instruct the source daemon to push the transfer archive.');

            return;
        }

        if (! $this->isTransferStillActive($transfer)) {
            $this->cancelNodes($transfer);
        }
    }

    private function isTransferStillActive(ServerTransfer $transfer): bool
    {
        return (bool) $transfer->fresh()?->isActive();
    }

    /**
     * @param  list<string>  $relations
     */
    private function cancelNodes(ServerTransfer $transfer, array $relations = ['sourceNode', 'targetNode']): void
    {
        foreach ($relations as $relation) {
            $this->notifyNodeCancel($transfer, $relation);
        }
    }

    private function abortOrchestration(ServerTransfer $transfer, string $error): void
    {
        $this->failActiveTransfer($transfer, $error);
        $this->cancelNodes($transfer);
    }

    private function failActiveTransfer(ServerTransfer $transfer, string $error): void
    {
        DB::transaction(function () use ($transfer, $error): void {
            $lockedTransfer = ServerTransfer::query()->lockForUpdate()->find($transfer->id);

            if (! $lockedTransfer || ! $lockedTransfer->isActive()) {
                return;
            }

            $server = Server::query()->lockForUpdate()->find($lockedTransfer->server_id);
            $this->failLockedTransfer($lockedTransfer, $server, $error);
        });

        $transfer->refresh();
    }

    private function failLockedTransfer(ServerTransfer $lockedTransfer, ?Server $server, string $error): void
    {
        $lockedTransfer->update([
            'status' => 'failed',
            'error' => $error,
        ]);

        $this->restoreTransferringServerOffline($server);
    }

    private function restoreTransferringServerOffline(?Server $server): void
    {
        if ($server && $server->status === 'transferring') {
            $server->update(['status' => 'offline']);
        }
    }

    /**
     * @param  array<string, mixed>  $payload
     */
    private function postTransferAction(
        Node $node,
        int $serverId,
        array $payload,
        int $timeoutSeconds = 10,
    ): ?Response {
        $node->loadMissing('credential');
        $callbackToken = $node->credential?->daemon_callback_token;
        $daemonUuid = $node->daemon_uuid;

        if (! $callbackToken || ! $daemonUuid) {
            return null;
        }

        $url = $node->daemonUrl(
            sprintf('/api/daemon/servers/%d/transfer', $serverId),
        );

        return Http::timeout($timeoutSeconds)
            ->withoutRedirecting()
            ->acceptJson()
            ->withToken($callbackToken)
            ->post($url, [
                ...$payload,
                'panel_version' => config('app.version'),
                'protocol_version' => config('app.protocol_version'),
                'uuid' => $daemonUuid,
            ]);
    }

    private function extractDaemonErrorMessage(?Response $response, string $fallback): string
    {
        if (! $response) {
            return $fallback;
        }

        $message = $response->json('message');

        return is_string($message) && $message !== '' ? $message : $fallback;
    }

    private function pushToTargetDaemon(Server $server): void
    {
        $callbackToken = $server->node->credential?->daemon_callback_token;
        $daemonUuid = $server->node->daemon_uuid;

        if (! $callbackToken || ! $daemonUuid) {
            return;
        }

        try {
            $url = $server->node->daemonUrl('/api/daemon/servers/sync');

            Http::timeout(10)
                ->withoutRedirecting()
                ->withToken($callbackToken)
                ->post($url, [
                    'panel_version' => config('app.version'),
                    'protocol_version' => config('app.protocol_version'),
                    'server' => $this->serverConfigurationService->payload($server),
                    'uuid' => $daemonUuid,
                ]);
        } catch (Throwable) {
            // Best effort.
        }
    }
}
