<?php

namespace App\Services;

use App\Models\Allocation;
use App\Models\Server;
use Illuminate\Support\Facades\DB;
use Illuminate\Validation\ValidationException;

class ServerAllocationService
{
    public function __construct(
        private AppSettingsService $appSettingsService,
        private ServerRemoteUpdateService $serverRemoteUpdateService,
    ) {}

    public function claim(Server $server): Allocation
    {
        abort_unless($this->appSettingsService->allocationsEnabled(), 403, 'Extra allocations are not enabled.');

        $available = DB::transaction(function () use ($server): ?Allocation {
            $lockedServer = Server::query()->lockForUpdate()->findOrFail($server->id);

            $this->backfillPrimaryAllocationOwnership($lockedServer);

            $extraCount = Allocation::query()
                ->where('server_id', $lockedServer->id)
                ->when(
                    $lockedServer->allocation_id !== null,
                    fn ($query) => $query->where('id', '!=', $lockedServer->allocation_id),
                )
                ->count();
            $limit = $lockedServer->allocation_limit ?? $this->appSettingsService->allocationsLimit();

            abort_unless($extraCount < $limit, 422, 'You have reached the maximum number of extra allocations.');

            $available = $this->claimNextAvailable($lockedServer, randomOrder: true);

            return $available;
        });

        if (! $available) {
            throw ValidationException::withMessages([
                'allocation' => 'No available allocations on this node. Ask an administrator to add more.',
            ]);
        }

        $this->syncServerConfiguration($server);

        return $available;
    }

    /**
     * Assign a specific (or next available) allocation on the server's node as an administrator.
     *
     * @return array{allocation: Allocation, synced: bool}
     */
    public function assign(Server $server, ?int $allocationId = null): array
    {
        $allocation = DB::transaction(function () use ($server, $allocationId): ?Allocation {
            $lockedServer = Server::query()->lockForUpdate()->findOrFail($server->id);

            if ($allocationId !== null) {
                $candidate = Allocation::query()
                    ->lockForUpdate()
                    ->find($allocationId);

                abort_if($candidate === null, 422, 'The selected allocation could not be found.');
                abort_if(
                    $candidate->node_id !== $lockedServer->node_id,
                    422,
                    'The selected allocation does not belong to the server node.',
                );

                $alreadyOwnedByThisServer = $candidate->server_id === $lockedServer->id
                    || $lockedServer->allocation_id === $candidate->id;
                abort_if(
                    $alreadyOwnedByThisServer,
                    422,
                    'This allocation is already assigned to this server.',
                );

                $assignedToAnotherServer = $candidate->server_id !== null
                    || Server::query()->where('allocation_id', $candidate->id)->exists();
                abort_if(
                    $assignedToAnotherServer,
                    422,
                    'This allocation is already assigned to another server.',
                );

                abort_if(
                    $candidate->isReservedByActiveTransfer(),
                    422,
                    'This allocation is reserved for an in-progress server transfer.',
                );

                $candidate->update(['server_id' => $lockedServer->id]);

                return $candidate;
            }

            return $this->claimNextAvailable($lockedServer, randomOrder: false);
        });

        if (! $allocation) {
            throw ValidationException::withMessages([
                'allocation' => 'No available allocations on this node. Add more allocations to the node first.',
            ]);
        }

        return [
            'allocation' => $allocation,
            'synced' => $this->syncServerConfiguration($server),
        ];
    }

    /**
     * @return array{unchanged: bool, synced: bool, server: Server}
     */
    public function setPrimary(Server $server, int $allocationId): array
    {
        $server->loadMissing(['allocation', 'cargo', 'node.credential', 'user']);
        $targetServer = clone $server;

        $unchanged = DB::transaction(function () use ($server, $allocationId): bool {
            $lockedServer = Server::query()->lockForUpdate()->findOrFail($server->id);

            $allocation = Allocation::query()
                ->where('id', $allocationId)
                ->where('node_id', $lockedServer->node_id)
                ->where(function ($query) use ($lockedServer): void {
                    $query->where('server_id', $lockedServer->id)
                        ->orWhere('id', $lockedServer->allocation_id);
                })
                ->lockForUpdate()
                ->first();

            abort_unless($allocation !== null, 422, 'This allocation does not belong to this server.');

            $assignedToAnotherServer = Server::query()
                ->where('allocation_id', $allocationId)
                ->where('id', '!=', $lockedServer->id)
                ->exists();

            abort_if(
                $assignedToAnotherServer,
                422,
                'This allocation is assigned to another server.',
            );

            if ($lockedServer->allocation_id === $allocationId) {
                if ($allocation->server_id !== $lockedServer->id) {
                    $allocation->update(['server_id' => $lockedServer->id]);
                }

                return true;
            }

            if ($lockedServer->allocation_id !== null) {
                $oldPrimaryOwnedByAnother = Server::query()
                    ->where('allocation_id', $lockedServer->allocation_id)
                    ->where('id', '!=', $lockedServer->id)
                    ->exists();

                if (! $oldPrimaryOwnedByAnother) {
                    Allocation::query()
                        ->whereKey($lockedServer->allocation_id)
                        ->where(function ($query) use ($lockedServer): void {
                            $query->whereNull('server_id')
                                ->orWhere('server_id', $lockedServer->id);
                        })
                        ->update(['server_id' => $lockedServer->id]);
                }
            }

            $lockedServer->update(['allocation_id' => $allocationId]);

            if ($allocation->server_id !== $lockedServer->id) {
                $allocation->update(['server_id' => $lockedServer->id]);
            }

            return false;
        });

        if ($unchanged) {
            return [
                'unchanged' => true,
                'synced' => true,
                'server' => $server,
            ];
        }

        $server->refresh()->loadMissing(['allocation', 'cargo', 'node.credential', 'user']);

        return [
            'unchanged' => false,
            'synced' => $this->serverRemoteUpdateService->push($targetServer, $server),
            'server' => $server,
        ];
    }

    public function release(Server $server, Allocation $allocation): bool
    {
        DB::transaction(function () use ($server, $allocation): void {
            $lockedServer = Server::query()->lockForUpdate()->findOrFail($server->id);
            $lockedAllocation = Allocation::query()->lockForUpdate()->findOrFail($allocation->id);

            abort_unless(
                $lockedAllocation->server_id === $lockedServer->id,
                422,
                'This allocation does not belong to this server.',
            );

            abort_unless(
                $lockedAllocation->id !== $lockedServer->allocation_id,
                422,
                'The primary allocation cannot be deleted.',
            );

            abort_if(
                Server::query()
                    ->where('allocation_id', $lockedAllocation->id)
                    ->where('id', '!=', $lockedServer->id)
                    ->exists(),
                422,
                'This allocation is assigned to another server.',
            );

            $lockedAllocation->update(['server_id' => null]);
        });

        return $this->syncServerConfiguration($server);
    }

    /**
     * Legacy servers may predate allocations.server_id; record ownership of the primary
     * allocation on the write path without overwriting another server's claim.
     */
    private function backfillPrimaryAllocationOwnership(Server $lockedServer): void
    {
        if ($lockedServer->allocation_id === null) {
            return;
        }

        $claimedByAnotherServer = Server::query()
            ->where('allocation_id', $lockedServer->allocation_id)
            ->where('id', '!=', $lockedServer->id)
            ->exists();

        if ($claimedByAnotherServer) {
            return;
        }

        Allocation::query()
            ->whereKey($lockedServer->allocation_id)
            ->whereNull('server_id')
            ->update(['server_id' => $lockedServer->id]);
    }

    private function claimNextAvailable(Server $lockedServer, bool $randomOrder): ?Allocation
    {
        $available = Allocation::query()
            ->where('node_id', $lockedServer->node_id)
            ->whereNull('server_id')
            ->whereDoesntHave('server')
            ->withoutActiveTransferReservation()
            ->when(
                $randomOrder,
                fn ($query) => $query->inRandomOrder(),
                fn ($query) => $query->orderBy('port')->orderBy('id'),
            )
            ->lockForUpdate()
            ->first();

        if (! $available) {
            return null;
        }

        $available->update(['server_id' => $lockedServer->id]);

        return $available;
    }

    private function syncServerConfiguration(Server $server): bool
    {
        $freshServer = Server::query()
            ->with(['allocation', 'cargo', 'node.credential', 'user'])
            ->find($server->id);

        if (! $freshServer || ! $freshServer->allocation) {
            return false;
        }

        return $this->serverRemoteUpdateService->push($freshServer);
    }
}
