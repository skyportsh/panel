<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Http\Requests\Admin\StoreServerRequest;
use App\Http\Requests\Admin\UpdateServerRequest;
use App\Http\Requests\Admin\UpdateServerStartupRequest;
use App\Models\Allocation;
use App\Models\Cargo;
use App\Models\Interconnect;
use App\Models\Node;
use App\Models\Server;
use App\Models\User;
use App\Services\Database\ServerDatabaseCleanupService;
use App\Services\ServerPowerService;
use App\Services\ServerRemoteUpdateService;
use App\Services\ServerTransferService;
use App\Support\AuditContext;
use App\Support\ServerVariables;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Pagination\LengthAwarePaginator;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Redirect;
use Illuminate\Support\Facades\Schema;
use Illuminate\Support\Str;
use Inertia\Inertia;
use Inertia\Response;
use InvalidArgumentException;
use Symfony\Component\HttpFoundation\StreamedResponse;

class ServersController extends Controller
{
    public function __construct(
        private ServerRemoteUpdateService $serverRemoteUpdateService,
        private ServerPowerService $serverPowerService,
        private ServerTransferService $serverTransferService,
        private ServerDatabaseCleanupService $serverDatabaseCleanupService,
        private AuditContext $auditContext,
    ) {}

    public function index(Request $request): Response
    {
        $servers = $this->serversPaginator($request);

        return Inertia::render('admin/servers', [
            'servers' => $servers,
            'filters' => [
                'search' => $request->input('search', ''),
            ],
            'users' => User::query()
                ->select('id', 'name', 'email')
                ->orderBy('name')
                ->get()
                ->map(
                    fn (User $user): array => [
                        'id' => $user->id,
                        'name' => $user->name,
                        'email' => $user->email,
                    ],
                )
                ->all(),
            'nodes' => Node::query()
                ->select('id', 'name')
                ->orderBy('name')
                ->get()
                ->map(
                    fn (Node $node): array => [
                        'id' => $node->id,
                        'name' => $node->name,
                    ],
                )
                ->all(),
            'allocations' => $this->allocationOptions(),
            'cargo' => Cargo::query()
                ->select('id', 'name', 'docker_images', 'variables')
                ->orderBy('name')
                ->get()
                ->map(
                    fn (Cargo $cargo): array => [
                        'id' => $cargo->id,
                        'name' => $cargo->name,
                        'docker_images' => collect($cargo->docker_images ?? [])
                            ->map(fn (string $image, string $label): array => [
                                'image' => $image,
                                'label' => $label,
                            ])
                            ->values()
                            ->all(),
                        'variables' => $cargo->variables ?? [],
                    ],
                )
                ->all(),
        ]);
    }

    protected function serversPaginator(Request $request): LengthAwarePaginator
    {
        if (! Schema::hasTable('servers') || ! Schema::hasTable('allocations')) {
            return $this->emptyServersPaginator($request);
        }

        $hasServerDatabases = Schema::hasTable('server_databases');

        return Server::query()
            ->with([
                'activeTransfer.sourceNode:id,name',
                'activeTransfer.targetNode:id,name',
                'allocation:id,node_id,bind_ip,port,ip_alias',
                'cargo:id,name',
                'node:id,name',
                'user:id,name,email',
            ])
            ->when($hasServerDatabases, fn ($query) => $query->withCount('databases'))
            ->when($request->input('search'), function (
                $query,
                string $search,
            ) {
                $query->where(function ($subQuery) use ($search) {
                    $subQuery
                        ->where('name', 'like', "%{$search}%")
                        ->orWhere('status', 'like', "%{$search}%")
                        ->orWhereHas(
                            'user',
                            fn ($userQuery) => $userQuery
                                ->where('name', 'like', "%{$search}%")
                                ->orWhere('email', 'like', "%{$search}%"),
                        )
                        ->orWhereHas(
                            'node',
                            fn ($nodeQuery) => $nodeQuery->where(
                                'name',
                                'like',
                                "%{$search}%",
                            ),
                        )
                        ->orWhereHas(
                            'cargo',
                            fn ($cargoQuery) => $cargoQuery->where(
                                'name',
                                'like',
                                "%{$search}%",
                            ),
                        );
                });
            })
            ->orderByDesc('updated_at')
            ->paginate(10)
            ->through(
                fn (Server $server): array => [
                    'allocation' => $server->allocation
                        ? [
                            'bind_ip' => $server->allocation->bind_ip,
                            'id' => $server->allocation->id,
                            'ip_alias' => $server->allocation->ip_alias,
                            'port' => $server->allocation->port,
                        ]
                        : null,
                    'cargo' => [
                        'id' => $server->cargo->id,
                        'name' => $server->cargo->name,
                    ],
                    'cpu_limit' => $server->cpu_limit,
                    'created_at' => $server->created_at?->toIso8601String(),
                    'disk_mib' => $server->disk_mib,
                    'backup_limit' => $server->backup_limit,
                    'allocation_limit' => $server->allocation_limit,
                    'database_limit' => $server->database_limit ?? 0,
                    'databases_count' => $hasServerDatabases ? (int) $server->databases_count : 0,
                    'id' => $server->id,
                    'last_error' => $server->last_error,
                    'memory_mib' => $server->memory_mib,
                    'name' => $server->name,
                    'node' => [
                        'id' => $server->node->id,
                        'name' => $server->node->name,
                    ],
                    'startup_command' => $server->cargo->startup_command,
                    'startup_command_override' => $server->startup_command_override,
                    'docker_image_override' => $server->docker_image_override,
                    'docker_image' => $server->docker_image,
                    'variables' => (object) ($server->variables ?? []),
                    'status' => $server->status,
                    'transfer' => $server->activeTransfer ? [
                        'id' => $server->activeTransfer->id,
                        'status' => $server->activeTransfer->status,
                        'progress' => $server->activeTransfer->progress,
                        'source_node' => $server->activeTransfer->sourceNode?->name,
                        'target_node' => $server->activeTransfer->targetNode?->name,
                    ] : null,
                    'updated_at' => $server->updated_at?->toIso8601String(),
                    'user' => [
                        'email' => $server->user->email,
                        'id' => $server->user->id,
                        'name' => $server->user->name,
                    ],
                ],
            )
            ->withQueryString();
    }

    protected function emptyServersPaginator(Request $request): LengthAwarePaginator
    {
        return (new LengthAwarePaginator(
            items: [],
            total: 0,
            perPage: 10,
            currentPage: $request->integer('page', 1),
        ))->withQueryString();
    }

    /**
     * @return array<int, array{bind_ip: string, id: int, ip_alias: ?string, node_id: int, port: int, server_id: ?int}>
     */
    protected function allocationOptions(): array
    {
        if (! Schema::hasTable('allocations')) {
            return [];
        }

        return Allocation::query()
            ->with('server:id,allocation_id')
            ->orderBy('port')
            ->get()
            ->map(
                fn (Allocation $allocation): array => [
                    'bind_ip' => $allocation->bind_ip,
                    'id' => $allocation->id,
                    'ip_alias' => $allocation->ip_alias,
                    'node_id' => $allocation->node_id,
                    'port' => $allocation->port,
                    'server_id' => $allocation->server?->id ?? $allocation->server_id,
                ],
            )
            ->all();
    }

    public function store(StoreServerRequest $request): RedirectResponse
    {
        $validated = $request->validated();
        $validated['backup_limit'] = $validated['backup_limit'] ?? 0;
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

        if ($this->serverRemoteUpdateService->push($server)) {
            return Redirect::back()->with(
                'success',
                'Server created. skyportd saved the server state.',
            );
        }

        return Redirect::back()
            ->with('success', 'Server created.')
            ->with(
                'warning',
                'skyportd could not be updated automatically. This server will need to be synced later.',
            );
    }

    public function update(
        UpdateServerRequest $request,
        Server $server,
    ): RedirectResponse {
        $server->loadMissing(['cargo', 'node.credential', 'user']);
        $targetServer = clone $server;
        $validated = $request->validated();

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

        if ($revokedSubusers > 0) {
            $this->auditContext->put([
                'server_id' => $server->id,
                'server_name' => $server->name,
                'revoked_subusers_count' => $revokedSubusers,
            ]);
        }

        $server->refresh()->loadMissing(['allocation', 'cargo', 'node.credential', 'user']);

        $synced = $this->serverRemoteUpdateService->push(
            $targetServer,
            $server,
        );

        if ($synced) {
            return Redirect::back()->with(
                'success',
                'Server updated. skyportd saved the new server state.',
            );
        }

        return Redirect::back()
            ->with('success', 'Server updated.')
            ->with(
                'warning',
                'skyportd could not be updated automatically. This server will need to be synced later.',
            );
    }

    public function updateStartup(
        UpdateServerStartupRequest $request,
        Server $server,
    ): RedirectResponse {
        $validated = $request->validated();

        $server->loadMissing(['allocation', 'cargo', 'node.credential', 'user']);
        $targetServer = clone $server;

        $attributes = [
            'startup_command_override' => ($validated['startup_command_override'] ?? null) ?: null,
            'docker_image_override' => ($validated['docker_image_override'] ?? null) ?: null,
        ];

        if ($request->has('variables')) {
            $attributes['variables'] = [
                ...($server->variables ?? []),
                ...($validated['variables'] ?? []),
            ];
            $attributes['variables'] = ServerVariables::overrides($server->cargo, $attributes['variables']);
        }

        $server->update($attributes);

        $server->refresh()->loadMissing(['allocation', 'cargo', 'node.credential', 'user']);

        $synced = $this->serverRemoteUpdateService->push($targetServer, $server);

        if ($synced) {
            return Redirect::back()->with('success', 'Startup settings updated. skyportd saved the new server state.');
        }

        return Redirect::back()
            ->with('success', 'Startup settings updated.')
            ->with('warning', 'skyportd could not be updated automatically.');
    }

    public function transfer(Request $request, Server $server): RedirectResponse
    {
        $validated = $request->validate([
            'target_node_id' => ['required', 'integer', 'exists:nodes,id'],
            'target_allocation_id' => ['required', 'integer', 'exists:allocations,id'],
        ]);

        abort_if(
            $server->status === 'transferring',
            422,
            'This server is already being transferred.',
        );

        abort_if(
            (int) $validated['target_node_id'] === $server->node_id,
            422,
            'The target node must be different from the current node.',
        );

        $this->ensureAllocationIsAvailable(
            (int) $validated['target_allocation_id'],
            (int) $validated['target_node_id'],
        );

        $this->serverTransferService->initiate(
            $server,
            (int) $validated['target_node_id'],
            (int) $validated['target_allocation_id'],
        );

        return Redirect::back()->with('success', 'Server transfer initiated.');
    }

    public function cancelTransfer(Server $server): RedirectResponse
    {
        $transfer = $server->activeTransfer;

        if (! $transfer) {
            return Redirect::back()->with('warning', 'No active transfer found.');
        }

        if (! $this->serverTransferService->cancel($transfer)) {
            return Redirect::back()->with('warning', 'Transfer is no longer active.');
        }

        return Redirect::back()->with('success', 'Transfer cancelled.');
    }

    public function destroy(Server $server): RedirectResponse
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

        if ($deletedRemotely && $databaseCleanupFailures === 0) {
            return Redirect::back()->with(
                'success',
                'Server deleted. skyportd removed the server state.',
            );
        }

        if (! $deletedRemotely && $databaseCleanupFailures > 0) {
            return Redirect::back()
                ->with('success', 'Server deleted.')
                ->with(
                    'warning',
                    'skyportd and one or more database hosts could not be updated automatically.',
                );
        }

        if ($databaseCleanupFailures > 0) {
            return Redirect::back()
                ->with('success', 'Server deleted.')
                ->with(
                    'warning',
                    'Some server databases could not be dropped on their database host automatically.',
                );
        }

        return Redirect::back()
            ->with('success', 'Server deleted.')
            ->with(
                'warning',
                'skyportd could not be updated automatically. This server may still exist on the node until it is reconciled.',
            );
    }

    public function downloadInstallLog(
        Server $server,
    ): StreamedResponse|RedirectResponse {
        $payload = $this->serverRemoteUpdateService->downloadInstallLog(
            $server,
        );

        if (! $payload) {
            return Redirect::back()->with(
                'warning',
                'skyportd could not provide the install log for this server.',
            );
        }

        return response()->streamDownload(
            function () use ($payload): void {
                echo $payload['contents'];
            },
            $payload['filename'],
            [
                'Content-Type' => $payload['content_type'],
                'X-Content-Type-Options' => 'nosniff',
            ],
        );
    }

    public function reinstall(Server $server): RedirectResponse
    {
        try {
            $this->serverPowerService->dispatch($server, 'reinstall');
        } catch (InvalidArgumentException $exception) {
            return Redirect::back()->with('warning', $exception->getMessage());
        }

        return Redirect::back()->with(
            'success',
            'Server reinstall requested. skyportd will clear the server files and install it again.',
        );
    }

    public function bulkDestroy(Request $request): RedirectResponse
    {
        $validated = $request->validate([
            'ids' => ['required', 'array'],
            'ids.*' => ['required', 'integer', 'exists:servers,id'],
        ]);

        $ids = $validated['ids'];
        $count = count($ids);
        $remoteFailures = 0;
        $databaseCleanupFailures = 0;

        Server::query()
            ->with(['node.credential'])
            ->whereIn('id', $ids)
            ->get()
            ->each(function (Server $server) use (&$remoteFailures, &$databaseCleanupFailures): void {
                if (! $this->serverRemoteUpdateService->delete($server)) {
                    $remoteFailures++;
                }

                $databaseCleanupFailures += $this->serverDatabaseCleanupService->dropAllForServer($server);

                DB::transaction(function () use ($server): void {
                    Allocation::query()
                        ->where('server_id', $server->id)
                        ->update(['server_id' => null]);

                    $server->delete();
                });
            });

        $response = Redirect::back()->with(
            'success',
            $count.' '.Str::plural('server', $count).' deleted.',
        );

        if ($remoteFailures > 0 || $databaseCleanupFailures > 0) {
            return $response->with(
                'warning',
                'Some servers or databases could not be cleaned up remotely.',
            );
        }

        return $response;
    }

    private function ensureAllocationIsAvailable(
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

    private function ensureNodeIsOnline(int $nodeId): void
    {
        $node = Node::query()->findOrFail($nodeId);

        abort_if(
            ! $node->isOnline(),
            422,
            'The selected node is not online. Servers can only be created on nodes that are currently connected.',
        );
    }
}
