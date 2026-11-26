<?php

namespace App\Services;

use App\Models\Allocation;
use App\Models\Server;
use App\Models\ServerTransfer;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Http;
use Throwable;

class ServerTransferService
{
    public function __construct(
        private ServerConfigurationService $serverConfigurationService,
    ) {}

    public function initiate(Server $server, int $targetNodeId, int $targetAllocationId): ServerTransfer
    {
        $server->loadMissing('node.credential');

        $transfer = ServerTransfer::query()->create([
            'server_id' => $server->id,
            'source_node_id' => $server->node_id,
            'target_node_id' => $targetNodeId,
            'target_allocation_id' => $targetAllocationId,
            'status' => 'archiving',
        ]);

        $server->update(['status' => 'transferring']);

        // Tell the source daemon to archive the server volume.
        $this->notifySourceDaemon($server, $transfer);

        return $transfer;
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

        if ($result['server']) {
            $this->notifySourceDaemonCancel($result['server'], $transfer);
        }

        return true;
    }

    public function handleProgress(ServerTransfer $transfer, array $payload): void
    {
        $status = $payload['transfer_status'] ?? null;

        if ($status === 'completed') {
            $this->finalizeTransfer($transfer, $payload);

            return;
        }

        $updated = DB::transaction(function () use ($transfer, $payload, $status): bool {
            $lockedTransfer = ServerTransfer::query()->lockForUpdate()->find($transfer->id);

            if (! $lockedTransfer || ! $lockedTransfer->isActive()) {
                return false;
            }

            $update = $this->progressUpdateAttributes($payload);

            if (! empty($update)) {
                $lockedTransfer->update($update);
            }

            if ($status === 'failed') {
                $server = Server::query()->lockForUpdate()->find($lockedTransfer->server_id);

                if ($server && $server->status === 'transferring') {
                    $server->update(['status' => 'offline']);
                }
            }

            return true;
        });

        if (! $updated) {
            return;
        }

        $transfer->refresh();

        if ($status === 'transferring') {
            $this->initiateTransferToTarget($transfer);
        }
    }

    /**
     * @param  array<string, mixed>  $payload
     */
    private function finalizeTransfer(ServerTransfer $transfer, array $payload = []): void
    {
        /** @var array{server: ?Server, mutated: bool} $result */
        $result = DB::transaction(function () use ($transfer, $payload): array {
            $lockedTransfer = ServerTransfer::query()->lockForUpdate()->find($transfer->id);

            if (! $lockedTransfer || ! $lockedTransfer->isActive()) {
                return ['server' => null, 'mutated' => false];
            }

            $server = Server::query()->lockForUpdate()->find($lockedTransfer->server_id);
            $targetAllocation = Allocation::query()->lockForUpdate()->find($lockedTransfer->target_allocation_id);

            $fail = function (string $error) use ($lockedTransfer, $server): array {
                $lockedTransfer->update(['status' => 'failed', 'error' => $error]);

                if ($server && $server->status === 'transferring') {
                    $server->update(['status' => 'offline']);
                }

                return ['server' => null, 'mutated' => true];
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

            $assignedViaServer = Server::query()
                ->where('allocation_id', $targetAllocation->id)
                ->where('id', '!=', $server->id)
                ->exists();

            $assignedViaAllocation = $targetAllocation->server_id !== null
                && $targetAllocation->server_id !== $server->id;

            if ($assignedViaServer || $assignedViaAllocation) {
                return $fail('Target allocation is already assigned to another server.');
            }

            $transferUpdate = $this->progressUpdateAttributes($payload);
            $transferUpdate['status'] = 'completed';
            $transferUpdate['progress'] = 100;
            $transferUpdate['error'] = null;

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

            return ['server' => $server, 'mutated' => true];
        });

        if ($result['mutated']) {
            $transfer->refresh();
        }

        $server = $result['server'];

        if (! $server) {
            return;
        }

        $server->refresh()->loadMissing(['allocation', 'cargo', 'node.credential', 'user']);

        $this->pushToTargetDaemon($server);

        $this->deleteFromSourceDaemon($transfer);
    }

    /**
     * @param  array<string, mixed>  $payload
     * @return array<string, mixed>
     */
    private function progressUpdateAttributes(array $payload): array
    {
        $update = [];

        if (isset($payload['transfer_status'])) {
            $update['status'] = $payload['transfer_status'];
        }

        if (isset($payload['transfer_progress'])) {
            $update['progress'] = min(100, max(0, (int) $payload['transfer_progress']));
        }

        if (isset($payload['transfer_archive_size'])) {
            $update['archive_size_bytes'] = (int) $payload['transfer_archive_size'];
        }

        if (isset($payload['transfer_error'])) {
            $update['error'] = $payload['transfer_error'];
        }

        return $update;
    }

    private function notifySourceDaemon(Server $server, ServerTransfer $transfer): void
    {
        $callbackToken = $server->node->credential?->daemon_callback_token;

        if (! $callbackToken) {
            return;
        }

        $scheme = $server->node->use_ssl ? 'https' : 'http';
        $url = sprintf(
            '%s://%s:%d/api/daemon/servers/%d/transfer',
            $scheme,
            $server->node->fqdn,
            $server->node->daemon_port,
            $server->id,
        );

        try {
            Http::timeout(10)
                ->withToken($callbackToken)
                ->post($url, [
                    'action' => 'archive',
                    'transfer_id' => $transfer->id,
                    'panel_version' => config('app.version'),
                    'uuid' => $server->node->daemon_uuid,
                ]);
        } catch (Throwable) {
            $transfer->update(['status' => 'failed', 'error' => 'Could not reach the source daemon.']);
            $server->update(['status' => 'offline']);
        }
    }

    private function notifySourceDaemonCancel(Server $server, ServerTransfer $transfer): void
    {
        $server->loadMissing('node.credential');
        $callbackToken = $server->node->credential?->daemon_callback_token;

        if (! $callbackToken) {
            return;
        }

        $scheme = $server->node->use_ssl ? 'https' : 'http';
        $url = sprintf(
            '%s://%s:%d/api/daemon/servers/%d/transfer',
            $scheme,
            $server->node->fqdn,
            $server->node->daemon_port,
            $server->id,
        );

        try {
            Http::timeout(10)
                ->withToken($callbackToken)
                ->post($url, [
                    'action' => 'cancel',
                    'transfer_id' => $transfer->id,
                    'panel_version' => config('app.version'),
                    'uuid' => $server->node->daemon_uuid,
                ]);
        } catch (Throwable) {
            // Best effort.
        }
    }

    private function initiateTransferToTarget(ServerTransfer $transfer): void
    {
        // The transfer of the archive from source → target is handled by the daemons directly.
        // The source daemon pushes the archive to the target daemon.
    }

    private function pushToTargetDaemon(Server $server): void
    {
        $callbackToken = $server->node->credential?->daemon_callback_token;
        $daemonUuid = $server->node->daemon_uuid;

        if (! $callbackToken || ! $daemonUuid) {
            return;
        }

        $scheme = $server->node->use_ssl ? 'https' : 'http';
        $url = sprintf(
            '%s://%s:%d/api/daemon/servers/sync',
            $scheme,
            $server->node->fqdn,
            $server->node->daemon_port,
        );

        try {
            Http::timeout(10)
                ->withToken($callbackToken)
                ->post($url, [
                    'panel_version' => config('app.version'),
                    'server' => $this->serverConfigurationService->payload($server),
                    'uuid' => $daemonUuid,
                ]);
        } catch (Throwable) {
            // Best effort.
        }
    }

    private function deleteFromSourceDaemon(ServerTransfer $transfer): void
    {
        $sourceNode = $transfer->sourceNode;
        $sourceNode->loadMissing('credential');

        $callbackToken = $sourceNode->credential?->daemon_callback_token;
        $daemonUuid = $sourceNode->daemon_uuid;

        if (! $callbackToken || ! $daemonUuid) {
            return;
        }

        $scheme = $sourceNode->use_ssl ? 'https' : 'http';
        $url = sprintf(
            '%s://%s:%d/api/daemon/servers/%d',
            $scheme,
            $sourceNode->fqdn,
            $sourceNode->daemon_port,
            $transfer->server_id,
        );

        try {
            Http::timeout(10)
                ->withToken($callbackToken)
                ->send('DELETE', $url, [
                    'json' => [
                        'panel_version' => config('app.version'),
                        'uuid' => $daemonUuid,
                    ],
                ]);
        } catch (Throwable) {
            // Best effort.
        }
    }
}
