<?php

namespace App\Http\Controllers\Client;

use App\Http\Controllers\Client\Concerns\AuthorizesServerAccess;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\UpdateServerPrimaryAllocationRequest;
use App\Models\Allocation;
use App\Models\Server;
use App\Models\ServerUser;
use App\Services\AppSettingsService;
use App\Services\ServerRemoteUpdateService;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Redirect;
use Inertia\Inertia;
use Inertia\Response;

class ServerAllocationsController extends Controller
{
    use AuthorizesServerAccess;

    public function __construct(
        private AppSettingsService $appSettingsService,
        private ServerRemoteUpdateService $serverRemoteUpdateService,
    ) {}

    public function index(Request $request, Server $server): Response
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_ALLOCATION_READ);

        $server->loadMissing(['allocation', 'allocations', 'node']);

        // Backfill server_id on the primary allocation for servers created
        // before the server_id column existed on allocations, without
        // overwriting ownership if another server already claims it.
        if (
            $server->allocation
            && $server->allocation->server_id === null
            && ! Server::query()
                ->where('allocation_id', $server->allocation->id)
                ->where('id', '!=', $server->id)
                ->exists()
        ) {
            $server->allocation->update(['server_id' => $server->id]);
        }

        $allocations = Allocation::query()
            ->where('node_id', $server->node_id)
            ->where(function ($query) use ($server): void {
                $query->where('server_id', $server->id)
                    ->orWhere('id', $server->allocation_id);
            })
            ->whereDoesntHave('server', fn ($query) => $query->where('id', '!=', $server->id))
            ->orderByRaw('id = ? DESC', [$server->allocation_id])
            ->orderBy('port')
            ->get()
            ->map(fn (Allocation $allocation): array => [
                'id' => $allocation->id,
                'bind_ip' => $allocation->bind_ip,
                'port' => $allocation->port,
                'ip_alias' => $allocation->ip_alias,
                'is_primary' => $allocation->id === $server->allocation_id,
            ])
            ->all();

        return Inertia::render('server/networking/allocations', [
            'server' => [
                'id' => $server->id,
                'name' => $server->name,
                'allocation_id' => $server->allocation_id,
                'status' => $server->status,
            ],
            'allocations' => $allocations,
            'allocationsEnabled' => $this->appSettingsService->allocationsEnabled(),
            'allocationsLimit' => $server->allocation_limit ?? $this->appSettingsService->allocationsLimit(),
            'currentAllocationCount' => max(0, count($allocations) - 1),
            'usesGlobalLimit' => $server->allocation_limit === null,
        ]);
    }

    public function store(Request $request, Server $server): RedirectResponse
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_ALLOCATION_CREATE);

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
            return Redirect::back()->withErrors([
                'allocation' => 'No available allocations on this node. Ask an administrator to add more.',
            ]);
        }

        return Redirect::back()->with('success', 'Allocation added.');
    }

    public function updatePrimary(Request $request, Server $server): RedirectResponse
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_ALLOCATION_UPDATE);

        $validated = app(UpdateServerPrimaryAllocationRequest::class)->validated();
        $allocationId = (int) $validated['allocation_id'];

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

            // Ensure the old primary allocation keeps its server_id so it
            // stays visible after the primary pointer moves away from it.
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
            return Redirect::back()->with('success', 'Primary allocation unchanged.');
        }

        $server->refresh()->loadMissing(['allocation', 'cargo', 'node.credential', 'user']);

        if ($this->serverRemoteUpdateService->push($targetServer, $server)) {
            return Redirect::back()->with('success', 'Primary allocation updated. skyportd saved the new server state.');
        }

        return Redirect::back()
            ->with('success', 'Primary allocation updated.')
            ->with('warning', 'skyportd could not be updated automatically. This server will need to be synced later.');
    }

    public function destroy(Request $request, Server $server, Allocation $allocation): RedirectResponse
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_ALLOCATION_DELETE);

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

        return Redirect::back()->with('success', 'Allocation released.');
    }
}
