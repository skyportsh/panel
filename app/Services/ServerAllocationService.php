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

            $extraCount = Allocation::query()
                ->where('server_id', $lockedServer->id)
                ->when(
                    $lockedServer->allocation_id !== null,
                    fn ($query) => $query->where('id', '!=', $lockedServer->allocation_id),
                )
                ->count();
            $limit = $lockedServer->allocation_limit ?? $this->appSettingsService->allocationsLimit();

            abort_unless($extraCount < $limit, 422, 'You have reached the maximum number of extra allocations.');

            $available = Allocation::query()
                ->where('node_id', $lockedServer->node_id)
                ->whereNull('server_id')
                ->whereDoesntHave('server')
                ->inRandomOrder()
                ->lockForUpdate()
                ->first();

            if (! $available) {
                return null;
            }

            $available->update(['server_id' => $lockedServer->id]);

            return $available;
        });

        if (! $available) {
            throw ValidationException::withMessages([
                'allocation' => 'No available allocations on this node. Ask an administrator to add more.',
            ]);
        }

        return $available;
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

    public function release(Server $server, Allocation $allocation): void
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
    }
}
