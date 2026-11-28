<?php

namespace App\Http\Controllers\Client;

use App\Http\Controllers\Client\Concerns\AuthorizesServerAccess;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\StoreInterconnectRequest;
use App\Models\Interconnect;
use App\Models\Server;
use App\Models\ServerUser;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Redirect;
use Inertia\Inertia;
use Inertia\Response;

/**
 * Manages owner/node-scoped private networks that can span multiple servers.
 *
 * Mutations are restricted to the owner or an administrator. A previous revision
 * granted SETTINGS subusers this right, which let a subuser on one server bridge,
 * detach, or delete the network links of other servers on the same node.
 */
class ServerInterconnectController extends Controller
{
    use AuthorizesServerAccess;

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

        $name = $request->validated('name');

        $alreadyExists = DB::transaction(function () use ($request, $server, $name): bool {
            $lockedServer = Server::query()->lockForUpdate()->findOrFail($server->id);
            $this->authorizeOwnerOrAdmin($request, $lockedServer, 'Only the server owner or an administrator can manage interconnects.');

            $existing = Interconnect::query()
                ->where('user_id', $lockedServer->user_id)
                ->where('node_id', $lockedServer->node_id)
                ->where('name', $name)
                ->exists();

            if ($existing) {
                return true;
            }

            $interconnect = Interconnect::query()->create([
                'user_id' => $lockedServer->user_id,
                'node_id' => $lockedServer->node_id,
                'name' => $name,
            ]);

            $interconnect->servers()->attach($lockedServer->id);

            return false;
        });

        if ($alreadyExists) {
            return Redirect::back()->withErrors([
                'name' => 'An interconnect with this name already exists on this node.',
            ]);
        }

        return Redirect::back()->with('success', 'Interconnect created.');
    }

    public function join(Request $request, Server $server, Interconnect $interconnect): RedirectResponse
    {
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an administrator can manage interconnects.');
        $this->authorizeInterconnectAccess($server, $interconnect);

        $alreadyMember = DB::transaction(function () use ($request, $server, $interconnect): bool {
            $lockedServer = Server::query()->lockForUpdate()->findOrFail($server->id);
            $this->authorizeOwnerOrAdmin($request, $lockedServer, 'Only the server owner or an administrator can manage interconnects.');
            $this->authorizeInterconnectAccess($lockedServer, $interconnect);

            if ($interconnect->servers()->where('server_id', $lockedServer->id)->exists()) {
                return true;
            }

            $interconnect->servers()->attach($lockedServer->id);

            return false;
        });

        if ($alreadyMember) {
            return Redirect::back()->with('success', 'Already a member.');
        }

        return Redirect::back()->with('success', 'Joined interconnect.');
    }

    public function leave(Request $request, Server $server, Interconnect $interconnect): RedirectResponse
    {
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an administrator can manage interconnects.');
        $this->authorizeInterconnectAccess($server, $interconnect);

        $interconnect->servers()->detach($server->id);

        if ($interconnect->servers()->count() === 0) {
            $interconnect->delete();

            return Redirect::back()->with('success', 'Left and deleted empty interconnect.');
        }

        return Redirect::back()->with('success', 'Left interconnect.');
    }

    public function addServer(Request $request, Server $server, Interconnect $interconnect): RedirectResponse
    {
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an administrator can manage interconnects.');
        $this->authorizeInterconnectAccess($server, $interconnect);

        $validated = $request->validate([
            'server_id' => ['required', 'integer', 'exists:servers,id'],
        ]);

        $targetServerId = (int) $validated['server_id'];

        [$alreadyMember, $targetServerName] = DB::transaction(function () use ($request, $server, $interconnect, $targetServerId): array {
            $serverIds = array_values(array_unique([$server->id, $targetServerId]));
            sort($serverIds);

            $lockedServers = Server::query()
                ->whereIn('id', $serverIds)
                ->orderBy('id')
                ->lockForUpdate()
                ->get()
                ->keyBy('id');

            $lockedServer = $lockedServers->get($server->id);
            $lockedTargetServer = $lockedServers->get($targetServerId);

            abort_if($lockedServer === null || $lockedTargetServer === null, 404);

            $this->authorizeOwnerOrAdmin($request, $lockedServer, 'Only the server owner or an administrator can manage interconnects.');
            $this->authorizeInterconnectAccess($lockedServer, $interconnect);

            abort_unless(
                $lockedTargetServer->user_id === $lockedServer->user_id && $lockedTargetServer->node_id === $lockedServer->node_id,
                422,
                'The server must belong to the same owner and be on the same node.',
            );

            if ($interconnect->servers()->where('server_id', $lockedTargetServer->id)->exists()) {
                return [true, $lockedTargetServer->name];
            }

            $interconnect->servers()->attach($lockedTargetServer->id);

            return [false, $lockedTargetServer->name];
        });

        if ($alreadyMember) {
            return Redirect::back()->with('success', 'Server is already a member.');
        }

        return Redirect::back()->with('success', "{$targetServerName} added to interconnect.");
    }

    public function removeServer(Request $request, Server $server, Interconnect $interconnect): RedirectResponse
    {
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an administrator can manage interconnects.');
        $this->authorizeInterconnectAccess($server, $interconnect);

        $validated = $request->validate([
            'server_id' => ['required', 'integer', 'exists:servers,id'],
        ]);

        $targetServer = Server::query()->findOrFail($validated['server_id']);

        abort_unless(
            $targetServer->user_id === $server->user_id && $targetServer->node_id === $server->node_id,
            422,
            'The server must belong to the same owner and be on the same node.',
        );

        $interconnect->servers()->detach($targetServer->id);

        if ($interconnect->servers()->count() === 0) {
            $interconnect->delete();

            return Redirect::back()->with('success', 'Server removed and empty interconnect deleted.');
        }

        return Redirect::back()->with('success', 'Server removed from interconnect.');
    }

    public function destroy(Request $request, Server $server, Interconnect $interconnect): RedirectResponse
    {
        $this->authorizeOwnerOrAdmin($request, $server, 'Only the server owner or an administrator can manage interconnects.');
        $this->authorizeInterconnectAccess($server, $interconnect);

        $interconnect->delete();

        return Redirect::back()->with('success', 'Interconnect deleted.');
    }

    private function authorizeInterconnectAccess(Server $server, Interconnect $interconnect): void
    {
        abort_unless(
            $interconnect->user_id === $server->user_id && $interconnect->node_id === $server->node_id,
            422,
            'This interconnect does not belong to this server\'s owner on this node.',
        );
    }
}
