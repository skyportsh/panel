<?php

namespace App\Services;

use App\Models\Interconnect;
use App\Models\Server;
use App\Models\User;
use Illuminate\Support\Facades\DB;
use Illuminate\Validation\ValidationException;

class ServerInterconnectService
{
    public function __construct(
        private ServerRemoteUpdateService $serverRemoteUpdateService,
    ) {}

    public function create(Server $server, User $actor, string $name): Interconnect
    {
        $interconnect = DB::transaction(function () use ($server, $actor, $name): ?Interconnect {
            $lockedServer = Server::query()->lockForUpdate()->findOrFail($server->id);
            $this->authorizeOwnerOrAdmin($actor, $lockedServer);

            $existing = Interconnect::query()
                ->where('user_id', $lockedServer->user_id)
                ->where('node_id', $lockedServer->node_id)
                ->where('name', $name)
                ->exists();

            if ($existing) {
                return null;
            }

            $interconnect = Interconnect::query()->create([
                'user_id' => $lockedServer->user_id,
                'node_id' => $lockedServer->node_id,
                'name' => $name,
            ]);

            $interconnect->servers()->attach($lockedServer->id);

            return $interconnect;
        });

        if ($interconnect === null) {
            throw ValidationException::withMessages([
                'name' => 'An interconnect with this name already exists on this node.',
            ]);
        }

        $this->syncServers([$server->id]);

        return $interconnect->load('servers:id,name,status');
    }

    public function join(Server $server, User $actor, Interconnect $interconnect): bool
    {
        $alreadyMember = DB::transaction(function () use ($server, $actor, $interconnect): bool {
            $lockedServer = Server::query()->lockForUpdate()->findOrFail($server->id);
            $this->authorizeOwnerOrAdmin($actor, $lockedServer);
            $this->authorizeInterconnectAccess($lockedServer, $interconnect);

            if ($interconnect->servers()->where('server_id', $lockedServer->id)->exists()) {
                return true;
            }

            $interconnect->servers()->attach($lockedServer->id);

            return false;
        });

        if (! $alreadyMember) {
            $this->syncServers([$server->id]);
        }

        return $alreadyMember;
    }

    /**
     * @return bool True when the interconnect became empty and was deleted.
     */
    public function leave(Server $server, User $actor, Interconnect $interconnect): bool
    {
        $this->authorizeOwnerOrAdmin($actor, $server);
        $this->authorizeInterconnectAccess($server, $interconnect);

        $interconnect->servers()->detach($server->id);

        $deleted = $this->deleteIfEmpty($interconnect);

        $this->syncServers([$server->id]);

        return $deleted;
    }

    /**
     * @return array{alreadyMember: bool, targetServerName: string}
     */
    public function addServer(Server $server, User $actor, Interconnect $interconnect, int $targetServerId): array
    {
        $this->authorizeOwnerOrAdmin($actor, $server);
        $this->authorizeInterconnectAccess($server, $interconnect);

        [$alreadyMember, $targetServerName] = DB::transaction(function () use ($server, $actor, $interconnect, $targetServerId): array {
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

            $this->authorizeOwnerOrAdmin($actor, $lockedServer);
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

        if (! $alreadyMember) {
            $this->syncServers([$targetServerId]);
        }

        return [
            'alreadyMember' => $alreadyMember,
            'targetServerName' => $targetServerName,
        ];
    }

    /**
     * @return bool True when the interconnect became empty and was deleted.
     */
    public function removeServer(Server $server, User $actor, Interconnect $interconnect, int $targetServerId): bool
    {
        $this->authorizeOwnerOrAdmin($actor, $server);
        $this->authorizeInterconnectAccess($server, $interconnect);

        $targetServer = Server::query()->findOrFail($targetServerId);

        abort_unless(
            $targetServer->user_id === $server->user_id && $targetServer->node_id === $server->node_id,
            422,
            'The server must belong to the same owner and be on the same node.',
        );

        $interconnect->servers()->detach($targetServer->id);

        $deleted = $this->deleteIfEmpty($interconnect);

        $this->syncServers([$targetServer->id]);

        return $deleted;
    }

    public function delete(Server $server, User $actor, Interconnect $interconnect): void
    {
        $this->authorizeOwnerOrAdmin($actor, $server);
        $this->authorizeInterconnectAccess($server, $interconnect);

        /** @var list<int> $memberServerIds */
        $memberServerIds = $interconnect->servers()->pluck('servers.id')->all();

        $interconnect->delete();

        $this->syncServers($memberServerIds);
    }

    private function deleteIfEmpty(Interconnect $interconnect): bool
    {
        if ($interconnect->servers()->count() === 0) {
            $interconnect->delete();

            return true;
        }

        return false;
    }

    /**
     * Push the updated configuration (including interconnect membership) to skyportd for each affected server.
     *
     * @param  array<int, int>  $serverIds
     */
    private function syncServers(array $serverIds): void
    {
        Server::query()
            ->whereIn('id', array_values(array_unique($serverIds)))
            ->with(['allocation', 'cargo', 'node.credential', 'user'])
            ->get()
            ->each(fn (Server $server): bool => $this->serverRemoteUpdateService->push($server));
    }

    public function authorizeInterconnectAccess(Server $server, Interconnect $interconnect): void
    {
        abort_unless(
            $interconnect->user_id === $server->user_id && $interconnect->node_id === $server->node_id,
            422,
            'This interconnect does not belong to this server\'s owner on this node.',
        );
    }

    private function authorizeOwnerOrAdmin(User $actor, Server $server): void
    {
        abort_unless(
            $actor->is_admin || $actor->id === $server->user_id,
            403,
            'Only the server owner or an administrator can manage interconnects.',
        );
    }
}
