<?php

namespace App\Http\Controllers;

use App\Models\Server;
use App\Models\ServerUser;
use Illuminate\Http\Request;
use Illuminate\Pagination\LengthAwarePaginator;
use Illuminate\Support\Facades\Schema;
use Inertia\Inertia;
use Inertia\Response;

class HomeController extends Controller
{
    public function index(Request $request): Response
    {
        $user = $request->user();
        $scope = $request->string('scope')->value();
        $rememberedScope = $request->cookie('home_server_scope');
        $showAll = $user?->is_admin && (
            $scope === 'all'
            || ($scope === '' && $rememberedScope === 'all')
        );
        $search = $request->string('search')->value();

        if (! Schema::hasTable('servers')) {
            return Inertia::render('dashboard', [
                'filters' => [
                    'scope' => $showAll ? 'all' : 'mine',
                    'search' => $search,
                ],
                'servers' => $this->emptyServersPaginator($request),
            ]);
        }

        $hasServerUsers = Schema::hasTable('server_users');

        $relations = ['allocation:id,bind_ip,port,ip_alias', 'user:id,name'];
        if ($hasServerUsers) {
            $relations['serverUsers'] = fn ($query) => $query->where('user_id', $user?->id);
        }

        $servers = Server::query()
            ->with($relations)
            ->when(
                ! $showAll,
                fn ($query) => $query->where(function ($subQuery) use ($user, $hasServerUsers): void {
                    $subQuery->where('user_id', $user?->id);

                    if ($hasServerUsers && $user !== null) {
                        $subQuery->orWhereHas(
                            'serverUsers',
                            fn ($serverUserQuery) => $serverUserQuery->where('user_id', $user->id),
                        );
                    }
                }),
            )
            ->when($search !== '', function ($query) use ($search, $showAll) {
                $query->where(function ($subQuery) use ($search, $showAll) {
                    $subQuery->where('name', 'like', "%{$search}%");

                    if ($showAll) {
                        $subQuery->orWhereHas(
                            'user',
                            fn ($userQuery) => $userQuery->where(
                                'name',
                                'like',
                                "%{$search}%",
                            ),
                        );
                    }
                });
            })
            ->orderBy('name')
            ->paginate(10)
            ->through(function (Server $server) use ($user, $hasServerUsers): array {
                $isOwner = $user !== null && $server->user_id === $user->id;
                $fullAccess = $isOwner || ($user?->is_admin ?? false);
                $subuser = $hasServerUsers ? $server->serverUsers->first() : null;

                return [
                    'allocation' => $server->allocation
                        ? [
                            'bind_ip' => $server->allocation->bind_ip,
                            'ip_alias' => $server->allocation->ip_alias,
                            'port' => $server->allocation->port,
                        ]
                        : null,
                    'can_console' => $fullAccess || ($subuser?->hasPermission(ServerUser::PERMISSION_CONTROL_CONSOLE) ?? false),
                    'cpu_limit' => $server->cpu_limit,
                    'entry_url' => $this->resolveEntryUrl($server, $fullAccess, $subuser),
                    'id' => $server->id,
                    'is_owner' => $isOwner,
                    'memory_mib' => $server->memory_mib,
                    'name' => $server->name,
                    'status' => $server->status,
                    'user' => [
                        'id' => $server->user->id,
                        'name' => $server->user->name,
                    ],
                ];
            })
            ->withQueryString();

        return Inertia::render('dashboard', [
            'filters' => [
                'scope' => $showAll ? 'all' : 'mine',
                'search' => $search,
            ],
            'servers' => $servers,
        ]);
    }

    protected function resolveEntryUrl(Server $server, bool $fullAccess, ?ServerUser $subuser): string
    {
        if ($fullAccess || $subuser?->hasPermission(ServerUser::PERMISSION_CONTROL_CONSOLE)) {
            return route('client.servers.console', $server->id, absolute: false);
        }

        $routes = [
            ServerUser::PERMISSION_FILE_READ => 'client.servers.files',
            ServerUser::PERMISSION_BACKUP_READ => 'client.servers.backups',
            ServerUser::PERMISSION_DATABASE_READ => 'client.servers.databases',
            ServerUser::PERMISSION_ALLOCATION_READ => 'client.servers.allocations',
            ServerUser::PERMISSION_FIREWALL_READ => 'client.servers.firewall',
            ServerUser::PERMISSION_SETTINGS_READ => 'client.servers.settings',
            ServerUser::PERMISSION_USER_READ => 'client.servers.users',
        ];

        foreach ($routes as $permission => $routeName) {
            if ($subuser?->hasPermission($permission)) {
                return route($routeName, $server->id, absolute: false);
            }
        }

        return route('client.servers.console', $server->id, absolute: false);
    }

    protected function emptyServersPaginator(
        Request $request,
    ): LengthAwarePaginator {
        return new LengthAwarePaginator(
            items: [],
            total: 0,
            perPage: 10,
            currentPage: $request->integer('page', 1),
        )->withQueryString();
    }
}
