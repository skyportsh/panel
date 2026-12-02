<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Http\Requests\Admin\StoreServerAllocationRequest;
use App\Http\Requests\Admin\StoreServerRequest;
use App\Http\Requests\Admin\UpdateServerRequest;
use App\Http\Requests\Admin\UpdateServerStartupRequest;
use App\Http\Requests\Client\UpdateServerPrimaryAllocationRequest;
use App\Models\Allocation;
use App\Models\Cargo;
use App\Models\Node;
use App\Models\Server;
use App\Models\ServerTransfer;
use App\Models\User;
use App\Services\ServerAllocationService;
use App\Services\ServerManagementService;
use App\Services\ServerPowerService;
use App\Services\ServerRemoteUpdateService;
use App\Services\ServerTransferService;
use App\Support\AuditContext;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Pagination\LengthAwarePaginator;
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
        private ServerManagementService $serverManagementService,
        private ServerAllocationService $serverAllocationService,
        private ServerRemoteUpdateService $serverRemoteUpdateService,
        private ServerPowerService $serverPowerService,
        private ServerTransferService $serverTransferService,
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
                'allocation:id,node_id,server_id,bind_ip,port,ip_alias',
                'allocations:id,node_id,server_id,bind_ip,port,ip_alias',
                'allocations.server:id,allocation_id',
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
                    'allocations' => $this->formatServerAllocations($server),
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
                    'transfer' => $server->activeTransfer
                        ? $this->formatTransfer($server->activeTransfer)
                        : null,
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
     * @return array<int, array{bind_ip: string, id: int, ip_alias: ?string, is_primary: bool, port: int}>
     */
    protected function formatServerAllocations(Server $server): array
    {
        $items = $server->allocations
            ->filter(fn (Allocation $allocation): bool => $allocation->node_id === $server->node_id
                && ($allocation->server === null || $allocation->server->id === $server->id));

        if (
            $server->allocation !== null
            && $server->allocation->node_id === $server->node_id
            && ! $items->contains('id', $server->allocation->id)
        ) {
            $items = $items->push($server->allocation);
        }

        return $items
            ->sortBy([
                fn (Allocation $a, Allocation $b): int => ($a->id === $server->allocation_id ? 0 : 1)
                    <=> ($b->id === $server->allocation_id ? 0 : 1),
                fn (Allocation $a, Allocation $b): int => $a->port <=> $b->port,
                fn (Allocation $a, Allocation $b): int => $a->id <=> $b->id,
            ])
            ->values()
            ->map(fn (Allocation $allocation): array => [
                'bind_ip' => $allocation->bind_ip,
                'id' => $allocation->id,
                'ip_alias' => $allocation->ip_alias,
                'is_primary' => $allocation->id === $server->allocation_id,
                'port' => $allocation->port,
            ])
            ->all();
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
        $result = $this->serverManagementService->create($request->validated());

        if ($result['synced']) {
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
        $result = $this->serverManagementService->update($server, $request->validated());

        if ($result['revokedSubusers'] > 0) {
            $this->auditContext->put([
                'server_id' => $result['server']->id,
                'server_name' => $result['server']->name,
                'revoked_subusers_count' => $result['revokedSubusers'],
            ]);
        }

        if ($result['synced']) {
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
        $result = $this->serverManagementService->updateStartup(
            $server,
            $request->validated(),
            $request->has('variables'),
        );

        if ($result['synced']) {
            return Redirect::back()->with('success', 'Startup settings updated. skyportd saved the new server state.');
        }

        return Redirect::back()
            ->with('success', 'Startup settings updated.')
            ->with('warning', 'skyportd could not be updated automatically.');
    }

    public function storeAllocation(
        StoreServerAllocationRequest $request,
        Server $server,
    ): RedirectResponse {
        $result = $this->serverAllocationService->assign($server, $request->allocationId());

        return $this->allocationSyncRedirect($result['synced'], 'Allocation added.');
    }

    public function updatePrimaryAllocation(
        UpdateServerPrimaryAllocationRequest $request,
        Server $server,
    ): RedirectResponse {
        $result = $this->serverAllocationService->setPrimary(
            $server,
            (int) $request->validated('allocation_id'),
        );

        if ($result['unchanged']) {
            return Redirect::back()->with('success', 'Primary allocation unchanged.');
        }

        return $this->allocationSyncRedirect($result['synced'], 'Primary allocation updated.');
    }

    public function destroyAllocation(Server $server, Allocation $allocation): RedirectResponse
    {
        abort_unless(
            $allocation->node_id === $server->node_id && $allocation->server_id === $server->id,
            422,
            'This allocation does not belong to this server.',
        );

        $synced = $this->serverAllocationService->release($server, $allocation);

        return $this->allocationSyncRedirect($synced, 'Allocation released.');
    }

    private function allocationSyncRedirect(bool $synced, string $message): RedirectResponse
    {
        if ($synced) {
            return Redirect::back()->with(
                'success',
                "{$message} skyportd saved the new server state.",
            );
        }

        return Redirect::back()
            ->with('success', $message)
            ->with(
                'warning',
                'skyportd could not be updated automatically. This server will need to be synced later.',
            );
    }

    public function transfer(Request $request, Server $server): RedirectResponse
    {
        $validated = $request->validate([
            'target_node_id' => ['required', 'integer', 'exists:nodes,id'],
            'target_allocation_id' => ['required', 'integer', 'exists:allocations,id'],
        ]);

        $transfer = $this->serverTransferService->initiate(
            $server,
            (int) $validated['target_node_id'],
            (int) $validated['target_allocation_id'],
        );

        if ($transfer->status === 'failed') {
            return Redirect::back()->with(
                'warning',
                $transfer->error ?: 'Failed to initiate server transfer.',
            );
        }

        return Redirect::back()->with('success', 'Server transfer initiated.');
    }

    public function showTransfer(Server $server): JsonResponse
    {
        $transfer = $server->latestTransfer()
            ->with(['sourceNode:id,name', 'targetNode:id,name'])
            ->first();

        return response()->json([
            'transfer' => $transfer ? $this->formatTransfer($transfer) : null,
        ]);
    }

    /**
     * @return array{id: int, status: string, is_active: bool, progress: int, bytes_done: ?int, bytes_total: ?int, bytes_per_second: ?int, error: ?string, source_cleanup: ?string, source_cleanup_error: ?string, source_node: ?string, target_node: ?string, started_at: ?string, updated_at: ?string}
     */
    protected function formatTransfer(ServerTransfer $transfer): array
    {
        return [
            'id' => $transfer->id,
            'status' => $transfer->status,
            'is_active' => $transfer->isActive(),
            'progress' => (int) ($transfer->progress ?? 0),
            'bytes_done' => $transfer->bytes_done,
            'bytes_total' => $transfer->bytes_total,
            'bytes_per_second' => $transfer->bytes_per_second,
            'error' => $transfer->error,
            'source_cleanup' => $transfer->sourceCleanupState(),
            'source_cleanup_error' => $transfer->source_cleanup_error,
            'source_node' => $transfer->sourceNode?->name,
            'target_node' => $transfer->targetNode?->name,
            'started_at' => $transfer->created_at?->toIso8601String(),
            'updated_at' => $transfer->updated_at?->toIso8601String(),
        ];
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
        $result = $this->serverManagementService->delete($server);
        $deletedRemotely = $result['deletedRemotely'];
        $databaseCleanupFailures = $result['databaseCleanupFailures'];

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

        $result = $this->serverManagementService->bulkDelete($validated['ids']);
        $count = count($validated['ids']);

        $response = Redirect::back()->with(
            'success',
            $count.' '.Str::plural('server', $count).' deleted.',
        );

        if ($result['remoteFailures'] > 0 || $result['databaseCleanupFailures'] > 0) {
            return $response->with(
                'warning',
                'Some servers or databases could not be cleaned up remotely.',
            );
        }

        return $response;
    }
}
