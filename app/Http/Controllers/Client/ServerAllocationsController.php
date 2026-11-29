<?php

namespace App\Http\Controllers\Client;

use App\Http\Controllers\Client\Concerns\AuthorizesServerAccess;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\UpdateServerPrimaryAllocationRequest;
use App\Models\Allocation;
use App\Models\Server;
use App\Models\ServerUser;
use App\Services\AppSettingsService;
use App\Services\ServerAllocationService;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Redirect;
use Inertia\Inertia;
use Inertia\Response;

class ServerAllocationsController extends Controller
{
    use AuthorizesServerAccess;

    public function __construct(
        private AppSettingsService $appSettingsService,
        private ServerAllocationService $serverAllocationService,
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

        $this->serverAllocationService->claim($server);

        return Redirect::back()->with('success', 'Allocation added.');
    }

    public function updatePrimary(Request $request, Server $server): RedirectResponse
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_ALLOCATION_UPDATE);

        $validated = app(UpdateServerPrimaryAllocationRequest::class)->validated();
        $result = $this->serverAllocationService->setPrimary($server, (int) $validated['allocation_id']);

        if ($result['unchanged']) {
            return Redirect::back()->with('success', 'Primary allocation unchanged.');
        }

        if ($result['synced']) {
            return Redirect::back()->with('success', 'Primary allocation updated. skyportd saved the new server state.');
        }

        return Redirect::back()
            ->with('success', 'Primary allocation updated.')
            ->with('warning', 'skyportd could not be updated automatically. This server will need to be synced later.');
    }

    public function destroy(Request $request, Server $server, Allocation $allocation): RedirectResponse
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_ALLOCATION_DELETE);

        $this->serverAllocationService->release($server, $allocation);

        return Redirect::back()->with('success', 'Allocation released.');
    }
}
