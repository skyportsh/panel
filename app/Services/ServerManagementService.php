<?php

namespace App\Services;

use App\Models\Allocation;
use App\Models\Cargo;
use App\Models\Interconnect;
use App\Models\Node;
use App\Models\Server;
use App\Services\Database\ServerDatabaseCleanupService;
use App\Support\ServerVariables;
use Illuminate\Support\Facades\DB;

class ServerManagementService
{
    public function __construct(
        private ServerRemoteUpdateService $serverRemoteUpdateService,
        private ServerPowerService $serverPowerService,
        private ServerTransferService $serverTransferService,
        private ServerDatabaseCleanupService $serverDatabaseCleanupService,
    ) {}

    /**
     * @param  array<string, mixed>  $validated
     * @return array{server: Server, synced: bool}
     */
    public function create(array $validated): array
    {
        $validated['backup_limit'] = $validated['backup_limit'] ?? 0;
        $validated['allocation_limit'] = $validated['allocation_limit'] ?? 0;
        $validated['database_limit'] = $validated['database_limit'] ?? 0;
        $validated['variables'] = ServerVariables::overrides(
            Cargo::query()->find($validated['cargo_id']),
            $validated['variables'] ?? [],
        );

        $server = DB::transaction(function () use ($validated): Server {
            $allocation = $this->ensureAllocationIsAvailable(
                (int) $validated['allocation_id'],
                (int) $validated['node_id'],
            );
            $this->ensureNodeIsOnline((int) $validated['node_id']);

            $server = Server::query()->create($validated + ['status' => 'installing']);
            $allocation->update(['server_id' => $server->id]);

            return $server;
        });

        $server->loadMissing(['allocation', 'cargo', 'node.credential', 'user']);
        $synced = $this->serverRemoteUpdateService->push($server);

        return [
            'server' => $server,
            'synced' => $synced,
        ];
    }

    /**
     * @param  array<string, mixed>  $validated
     * @return array{server: Server, synced: bool, revokedSubusers: int}
     */
    public function update(Server $server, array $validated): array
    {
        if (array_key_exists('backup_limit', $validated)) {
            $validated['backup_limit'] = $validated['backup_limit'] ?? 0;
        }
        if (array_key_exists('allocation_limit', $validated)) {
            $validated['allocation_limit'] = $validated['allocation_limit'] ?? 0;
        }
        if (array_key_exists('database_limit', $validated)) {
            $validated['database_limit'] = $validated['database_limit'] ?? 0;
        }

        $server->loadMissing(['cargo', 'node.credential', 'user']);
        $targetServer = clone $server;

        $revokedSubusers = DB::transaction(function () use ($server, $validated): int {
            $lockedServer = Server::query()->lockForUpdate()->findOrFail($server->id);
            $previousUserId = (int) $lockedServer->user_id;
            $newUserId = (int) $validated['user_id'];
            $previousAllocationId = $lockedServer->allocation_id;
            $newAllocationId = (int) $validated['allocation_id'];

            $newAllocation = $this->ensureAllocationIsAvailable(
                $newAllocationId,
                (int) $validated['node_id'],
                $lockedServer,
            );

            $lockedServer->update($validated);
            $revokedSubusers = 0;

            if ($previousUserId !== $newUserId) {
                $attachedInterconnectIds = $lockedServer->interconnects()
                    ->pluck('interconnects.id')
                    ->all();

                $lockedServer->interconnects()->detach();

                if ($attachedInterconnectIds !== []) {
                    Interconnect::query()
                        ->whereIn('id', $attachedInterconnectIds)
                        ->doesntHave('servers')
                        ->delete();
                }

                $revokedSubusers = $lockedServer->serverUsers()->count();
                $lockedServer->serverUsers()->delete();
            }

            if ($previousAllocationId !== null && $previousAllocationId !== $newAllocationId) {
                Allocation::query()
                    ->whereKey($previousAllocationId)
                    ->where('server_id', $lockedServer->id)
                    ->update(['server_id' => null]);
            }

            if ($newAllocation->server_id !== $lockedServer->id) {
                $newAllocation->update(['server_id' => $lockedServer->id]);
            }

            return $revokedSubusers;
        });

        $server->refresh()->loadMissing(['allocation', 'cargo', 'node.credential', 'user']);

        $synced = $this->serverRemoteUpdateService->push(
            $targetServer,
            $server,
        );

        return [
            'server' => $server,
            'synced' => $synced,
            'revokedSubusers' => $revokedSubusers,
        ];
    }

    /**
     * @param  array<string, mixed>  $validated
     * @return array{server: Server, synced: bool}
     */
    public function updateStartup(Server $server, array $validated, bool $hasVariables): array
    {
        $server->loadMissing(['allocation', 'cargo', 'node.credential', 'user']);
        $targetServer = clone $server;

        $attributes = [
            'startup_command_override' => ($validated['startup_command_override'] ?? null) ?: null,
            'docker_image_override' => ($validated['docker_image_override'] ?? null) ?: null,
        ];

        if ($hasVariables) {
            $attributes['variables'] = [
                ...($server->variables ?? []),
                ...($validated['variables'] ?? []),
            ];
            $attributes['variables'] = ServerVariables::overrides($server->cargo, $attributes['variables']);
        }

        $server->update($attributes);
        $server->refresh()->loadMissing(['allocation', 'cargo', 'node.credential', 'user']);

        return [
            'server' => $server,
            'synced' => $this->serverRemoteUpdateService->push($targetServer, $server),
        ];
    }

    /**
     * @return array{deletedRemotely: bool, databaseCleanupFailures: int}
     */
    public function delete(Server $server): array
    {
        $server->loadMissing(['node.credential']);
        $deletedRemotely = $this->serverRemoteUpdateService->delete($server);
        $databaseCleanupFailures = $this->serverDatabaseCleanupService->dropAllForServer($server);

        DB::transaction(function () use ($server): void {
            Allocation::query()
                ->where('server_id', $server->id)
                ->update(['server_id' => null]);

            $server->delete();
        });

        return [
            'deletedRemotely' => $deletedRemotely,
            'databaseCleanupFailures' => $databaseCleanupFailures,
        ];
    }

    /**
     * @param  array<int, int|string>  $ids
     * @return array{deletedCount: int, remoteFailures: int, databaseCleanupFailures: int}
     */
    public function bulkDelete(array $ids): array
    {
        $normalizedIds = collect($ids)
            ->map(static fn (int|string $id): int => (int) $id)
            ->unique()
            ->values()
            ->all();

        $remoteFailures = 0;
        $databaseCleanupFailures = 0;
        $deletedCount = 0;

        Server::query()
            ->with(['node.credential'])
            ->whereIn('id', $normalizedIds)
            ->orderBy('id')
            ->get()
            ->each(function (Server $server) use (&$remoteFailures, &$databaseCleanupFailures, &$deletedCount): void {
                $result = $this->delete($server);

                if (! $result['deletedRemotely']) {
                    $remoteFailures++;
                }

                $databaseCleanupFailures += $result['databaseCleanupFailures'];
                $deletedCount++;
            });

        return [
            'deletedCount' => $deletedCount,
            'remoteFailures' => $remoteFailures,
            'databaseCleanupFailures' => $databaseCleanupFailures,
        ];
    }

    public function ensureAllocationIsAvailable(
        int $allocationId,
        int $nodeId,
        ?Server $server = null,
    ): Allocation {
        $allocation = Allocation::query()
            ->lockForUpdate()
            ->findOrFail($allocationId);

        abort_if(
            $allocation->node_id !== $nodeId,
            422,
            'The selected allocation does not belong to the selected node.',
        );

        $assignedViaServer = Server::query()
            ->where('allocation_id', $allocationId)
            ->when(
                $server !== null,
                fn ($query) => $query->where('id', '!=', $server->id),
            )
            ->exists();

        $assignedViaAllocation = Allocation::query()
            ->whereKey($allocationId)
            ->whereNotNull('server_id')
            ->when(
                $server !== null,
                fn ($query) => $query->where('server_id', '!=', $server->id),
            )
            ->exists();

        abort_if(
            $assignedViaServer || $assignedViaAllocation,
            422,
            'The selected allocation is already assigned to another server.',
        );

        return $allocation;
    }

    public function ensureNodeIsOnline(int $nodeId): void
    {
        $node = Node::query()->findOrFail($nodeId);

        abort_if(
            ! $node->isOnline(),
            422,
            'The selected node is not online. Servers can only be created on nodes that are currently connected.',
        );
    }

    public function initiateTransfer(Server $server, int $targetNodeId, int $targetAllocationId): mixed
    {
        abort_if(
            $server->status === 'transferring',
            422,
            'This server is already being transferred.',
        );

        abort_if(
            $targetNodeId === $server->node_id,
            422,
            'The target node must be different from the current node.',
        );

        DB::transaction(function () use ($targetAllocationId, $targetNodeId): void {
            $this->ensureAllocationIsAvailable($targetAllocationId, $targetNodeId);
        });

        return $this->serverTransferService->initiate($server, $targetNodeId, $targetAllocationId);
    }

    public function reinstall(Server $server): Server
    {
        return $this->serverPowerService->dispatch($server, 'reinstall');
    }
}
