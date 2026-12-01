<?php

namespace App\Http\Controllers\Api\V1\Application;

use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Admin\StoreServerRequest;
use App\Http\Requests\Admin\UpdateServerRequest;
use App\Http\Requests\Admin\UpdateServerStartupRequest;
use App\Http\Resources\Api\V1\ApplicationServerResource;
use App\Models\Server;
use App\Services\ServerManagementService;
use App\Services\ServerRemoteUpdateService;
use App\Services\ServerTransferService;
use App\Support\AuditContext;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use InvalidArgumentException;
use Symfony\Component\HttpFoundation\Response;
use Symfony\Component\HttpFoundation\StreamedResponse;

class ServerController extends Controller
{
    use FormatsApiResponses;

    public function __construct(
        private ServerManagementService $serverManagementService,
        private ServerRemoteUpdateService $serverRemoteUpdateService,
        private ServerTransferService $serverTransferService,
        private AuditContext $auditContext,
    ) {}

    public function index(Request $request): JsonResponse
    {
        $includes = $this->requestedIncludes($request, ['user', 'node', 'cargo', 'allocation', 'allocations', 'transfer']);
        $relations = [];

        if (in_array('user', $includes, true)) {
            $relations[] = 'user:id,name,email';
        }

        if (in_array('node', $includes, true)) {
            $relations[] = 'node:id,name,fqdn,sftp_port,status,last_seen_at';
        }

        if (in_array('cargo', $includes, true)) {
            $relations[] = 'cargo:id,name,slug,startup_command';
        }

        if (in_array('allocation', $includes, true)) {
            $relations[] = 'allocation:id,node_id,server_id,bind_ip,port,ip_alias';
        }

        if (in_array('allocations', $includes, true)) {
            $relations[] = 'allocations:id,node_id,server_id,bind_ip,port,ip_alias';
        }

        if (in_array('transfer', $includes, true)) {
            $relations[] = 'activeTransfer';
        }

        $query = Server::query()
            ->with($relations)
            ->withCount('databases')
            ->when($request->filled('user_id'), fn ($q) => $q->where('user_id', $request->integer('user_id')))
            ->when($request->filled('node_id'), fn ($q) => $q->where('node_id', $request->integer('node_id')))
            ->when($request->filled('cargo_id'), fn ($q) => $q->where('cargo_id', $request->integer('cargo_id')))
            ->when($request->filled('status'), fn ($q) => $q->where('status', $request->string('status')->value()))
            ->when($request->filled('search'), function ($q) use ($request): void {
                $search = $request->string('search')->value();
                $q->where(function ($sub) use ($search): void {
                    $sub->where('name', 'like', "%{$search}%")
                        ->orWhere('status', 'like', "%{$search}%");
                });
            })
            ->orderBy('id');

        return $this->collectionResponse(
            $this->paginateQuery($query, $request),
            'server',
            fn (Server $server): array => ApplicationServerResource::transform($server),
        );
    }

    public function store(StoreServerRequest $request): JsonResponse
    {
        $result = $this->serverManagementService->create($request->validated());

        return $this->resourceResponse(
            'server',
            ApplicationServerResource::transform($result['server']),
            Response::HTTP_CREATED,
            ['daemon_synced' => $result['synced']],
        );
    }

    public function show(Request $request, Server $server): JsonResponse
    {
        $includes = $this->requestedIncludes($request, ['user', 'node', 'cargo', 'allocation', 'allocations', 'transfer']);
        $relations = [
            'allocation:id,node_id,server_id,bind_ip,port,ip_alias',
            'cargo:id,name,slug,startup_command',
            'node:id,name,fqdn,sftp_port,status,last_seen_at',
            'user:id,name,email',
            'activeTransfer',
        ];

        if (in_array('allocations', $includes, true)) {
            $relations[] = 'allocations:id,node_id,server_id,bind_ip,port,ip_alias';
        }

        $server->loadMissing($relations);
        $server->loadCount('databases');

        return $this->resourceResponse('server', ApplicationServerResource::transform($server));
    }

    public function update(UpdateServerRequest $request, Server $server): JsonResponse
    {
        $result = $this->serverManagementService->update($server, $request->validated());

        if ($result['revokedSubusers'] > 0) {
            $this->auditContext->put([
                'server_id' => $result['server']->id,
                'server_name' => $result['server']->name,
                'revoked_subusers_count' => $result['revokedSubusers'],
            ]);
        }

        return $this->resourceResponse(
            'server',
            ApplicationServerResource::transform($result['server']),
            Response::HTTP_OK,
            ['daemon_synced' => $result['synced']],
        );
    }

    public function updateStartup(UpdateServerStartupRequest $request, Server $server): JsonResponse
    {
        $result = $this->serverManagementService->updateStartup(
            $server,
            $request->validated(),
            $request->has('variables'),
        );

        return $this->resourceResponse(
            'server',
            ApplicationServerResource::transform($result['server']),
            Response::HTTP_OK,
            ['daemon_synced' => $result['synced']],
        );
    }

    public function reinstall(Server $server): JsonResponse
    {
        try {
            $updated = $this->serverManagementService->reinstall($server);
        } catch (InvalidArgumentException $exception) {
            return $this->errorResponse(
                'DaemonReinstallError',
                Response::HTTP_UNPROCESSABLE_ENTITY,
                $exception->getMessage(),
            );
        }

        return $this->resourceResponse('server', ApplicationServerResource::transform($updated));
    }

    public function installLog(Server $server): StreamedResponse|JsonResponse
    {
        $payload = $this->serverRemoteUpdateService->downloadInstallLog($server);

        if (! $payload) {
            return $this->errorResponse(
                'InstallLogUnavailable',
                Response::HTTP_BAD_GATEWAY,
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

    public function transfer(Request $request, Server $server): JsonResponse
    {
        $validated = $request->validate([
            'target_node_id' => ['required', 'integer', 'exists:nodes,id'],
            'target_allocation_id' => ['required', 'integer', 'exists:allocations,id'],
        ]);

        $transfer = $this->serverManagementService->initiateTransfer(
            $server,
            (int) $validated['target_node_id'],
            (int) $validated['target_allocation_id'],
        );

        return $this->resourceResponse('server_transfer', [
            'id' => $transfer->id,
            'server_id' => $transfer->server_id,
            'source_node_id' => $transfer->source_node_id,
            'target_node_id' => $transfer->target_node_id,
            'target_allocation_id' => $transfer->target_allocation_id,
            'status' => $transfer->status,
            'progress' => $transfer->progress,
        ], Response::HTTP_ACCEPTED);
    }

    public function cancelTransfer(Server $server): JsonResponse
    {
        $transfer = $server->activeTransfer;

        if (! $transfer) {
            return $this->errorResponse(
                'NoActiveTransfer',
                Response::HTTP_UNPROCESSABLE_ENTITY,
                'No active transfer found.',
            );
        }

        if (! $this->serverTransferService->cancel($transfer)) {
            return $this->errorResponse(
                'TransferNotActive',
                Response::HTTP_UNPROCESSABLE_ENTITY,
                'Transfer is no longer active.',
            );
        }

        return $this->resourceResponse('server_transfer', [
            'id' => $transfer->id,
            'status' => 'cancelled',
        ]);
    }

    public function destroy(Server $server): JsonResponse
    {
        $result = $this->serverManagementService->delete($server);

        if (! $result['deletedRemotely'] || $result['databaseCleanupFailures'] > 0) {
            return $this->resourceResponse('server_deletion', [
                'deleted' => true,
                'daemon_deleted' => $result['deletedRemotely'],
                'database_cleanup_failures' => $result['databaseCleanupFailures'],
            ]);
        }

        return $this->emptyResponse();
    }

    public function bulkDestroy(Request $request): JsonResponse
    {
        $maxBulk = (int) config('api.limits.max_bulk_items', 100);
        $validated = $request->validate([
            'ids' => ['required', 'array', 'min:1', "max:{$maxBulk}"],
            'ids.*' => ['required', 'integer', 'exists:servers,id'],
        ]);

        $result = $this->serverManagementService->bulkDelete($validated['ids']);

        return $this->resourceResponse('bulk_server_deletion', [
            'deleted_count' => $result['deletedCount'],
            'remote_failures' => $result['remoteFailures'],
            'database_cleanup_failures' => $result['databaseCleanupFailures'],
        ]);
    }
}
