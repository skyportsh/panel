<?php

namespace App\Http\Controllers\Client;

use App\Http\Controllers\Client\Concerns\AuthorizesServerAccess;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\StoreInterconnectRequest;
use App\Models\Interconnect;
use App\Models\Server;
use App\Models\ServerUser;
use App\Services\ServerInterconnectService;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Redirect;
use Inertia\Inertia;
use Inertia\Response;

class ServerInterconnectController extends Controller
{
    use AuthorizesServerAccess;

    public function __construct(
        private ServerInterconnectService $serverInterconnectService,
    ) {}

    public function index(Request $request, Server $server): Response
    {
        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_SETTINGS_READ);

        $server->loadMissing('interconnects.servers');

        $interconnects = Interconnect::query()
            ->where('user_id', $server->user_id)
            ->where('node_id', $server->node_id)
            ->with('servers:id,name,status')
            ->orderBy('name')
            ->get()
            ->map(fn (Interconnect $ic): array => [
                'id' => $ic->id,
                'name' => $ic->name,
                'servers' => $ic->servers->map(fn (Server $s): array => [
                    'id' => $s->id,
                    'name' => $s->name,
                    'status' => $s->status,
                ])->all(),
                'is_member' => $ic->servers->contains('id', $server->id),
            ])
            ->all();

        $canManage = $this->isOwnerOrAdmin($request, $server);

        $eligibleServers = $canManage
            ? Server::query()
                ->where('user_id', $server->user_id)
                ->where('node_id', $server->node_id)
                ->select(['id', 'name', 'status'])
                ->orderBy('name')
                ->get()
                ->map(fn (Server $s): array => [
                    'id' => $s->id,
                    'name' => $s->name,
                    'status' => $s->status,
                ])
                ->all()
            : [];

        return Inertia::render('server/networking/interconnect', [
            'server' => [
                'id' => $server->id,
                'name' => $server->name,
                'status' => $server->status,
            ],
            'interconnects' => $interconnects,
            'eligibleServers' => $eligibleServers,
            'isOwner' => $request->user()?->id === $server->user_id,
            'canManage' => $canManage,
        ]);
    }

    public function store(StoreInterconnectRequest $request, Server $server): RedirectResponse
    {
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an administrator can manage interconnects.');

        $this->serverInterconnectService->create($server, $request->user(), $request->validated('name'));

        return Redirect::back()->with('success', 'Interconnect created.');
    }

    public function join(Request $request, Server $server, Interconnect $interconnect): RedirectResponse
    {
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an administrator can manage interconnects.');

        $alreadyMember = $this->serverInterconnectService->join($server, $request->user(), $interconnect);

        if ($alreadyMember) {
            return Redirect::back()->with('success', 'Already a member.');
        }

        return Redirect::back()->with('success', 'Joined interconnect.');
    }

    public function leave(Request $request, Server $server, Interconnect $interconnect): RedirectResponse
    {
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an administrator can manage interconnects.');

        $deletedEmpty = $this->serverInterconnectService->leave($server, $request->user(), $interconnect);

        if ($deletedEmpty) {
            return Redirect::back()->with('success', 'Left and deleted empty interconnect.');
        }

        return Redirect::back()->with('success', 'Left interconnect.');
    }

    public function addServer(Request $request, Server $server, Interconnect $interconnect): RedirectResponse
    {
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an administrator can manage interconnects.');

        $validated = $request->validate([
            'server_id' => ['required', 'integer', 'exists:servers,id'],
        ]);

        $result = $this->serverInterconnectService->addServer(
            $server,
            $request->user(),
            $interconnect,
            (int) $validated['server_id'],
        );

        if ($result['alreadyMember']) {
            return Redirect::back()->with('success', 'Server is already a member.');
        }

        return Redirect::back()->with('success', "{$result['targetServerName']} added to interconnect.");
    }

    public function removeServer(Request $request, Server $server, Interconnect $interconnect): RedirectResponse
    {
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an administrator can manage interconnects.');

        $validated = $request->validate([
            'server_id' => ['required', 'integer', 'exists:servers,id'],
        ]);

        $deletedEmpty = $this->serverInterconnectService->removeServer(
            $server,
            $request->user(),
            $interconnect,
            (int) $validated['server_id'],
        );

        if ($deletedEmpty) {
            return Redirect::back()->with('success', 'Server removed and empty interconnect deleted.');
        }

        return Redirect::back()->with('success', 'Server removed from interconnect.');
    }

    public function destroy(Request $request, Server $server, Interconnect $interconnect): RedirectResponse
    {
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an administrator can manage interconnects.');

        $this->serverInterconnectService->delete($server, $request->user(), $interconnect);

        return Redirect::back()->with('success', 'Interconnect deleted.');
    }
}
