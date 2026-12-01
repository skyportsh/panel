<?php

namespace App\Http\Controllers\Api\V1\Client;

use App\Http\Controllers\Api\V1\Concerns\AuthorizesApiServerAccess;
use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\StoreServerPowerRequest;
use App\Http\Resources\Api\V1\ClientServerResource;
use App\Models\Server;
use App\Models\ServerUser;
use App\Models\User;
use App\Services\ServerPowerService;
use App\Services\ServerWebsocketTokenService;
use App\Support\AuditContext;
use App\Support\ServerPowerState;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use InvalidArgumentException;
use Symfony\Component\HttpFoundation\Response;

class ServerController extends Controller
{
    use AuthorizesApiServerAccess;
    use FormatsApiResponses;

    public function __construct(
        private ServerPowerService $serverPowerService,
        private ServerWebsocketTokenService $serverWebsocketTokenService,
        private AuditContext $auditContext,
    ) {}

    public function index(Request $request): JsonResponse
    {
        /** @var User $user */
        $user = $request->user();
        $apiKey = $this->apiKey($request);
        $showAll = $user->is_admin && $request->query('scope') === 'all';

        $includes = $this->requestedIncludes($request, ['node', 'cargo', 'allocation', 'allocations']);
        $relations = [
            'allocation:id,node_id,server_id,bind_ip,port,ip_alias',
            'serverUsers' => fn ($query) => $query->where('user_id', $user->id),
        ];

        if (in_array('node', $includes, true)) {
            $relations[] = 'node:id,name,fqdn,sftp_port,status,last_seen_at';
        }

        if (in_array('cargo', $includes, true)) {
            $relations[] = 'cargo:id,name,slug,docker_images';
        }

        if (in_array('allocations', $includes, true)) {
            $relations[] = 'allocations:id,node_id,server_id,bind_ip,port,ip_alias';
        }

        $query = Server::query()
            ->with($relations)
            ->when(
                ! $showAll,
                fn ($q) => $q->where(function ($sub) use ($user): void {
                    $sub->where('user_id', $user->id)
                        ->orWhereHas('serverUsers', fn ($su) => $su->where('user_id', $user->id));
                }),
            );

        if ($apiKey->allowed_servers !== null) {
            $allowedIds = array_map('intval', $apiKey->allowed_servers);
            $query->whereIn('id', $allowedIds === [] ? [-1] : $allowedIds);
        }

        if ($request->filled('status')) {
            $query->where('status', $request->string('status')->value());
        }

        if ($request->filled('node_id')) {
            $query->where('node_id', $request->integer('node_id'));
        }

        if ($request->filled('search')) {
            $search = $request->string('search')->value();
            $query->where('name', 'like', "%{$search}%");
        }

        $query->orderBy('id');

        return $this->collectionResponse(
            $this->paginateQuery($query, $request),
            'server',
            fn (Server $server): array => ClientServerResource::transform(
                $server,
                $user->id,
                $this->effectiveServerPermissions($request, $server),
            ),
        );
    }

    public function show(Request $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, 'server.read');

        $includes = $this->requestedIncludes($request, ['node', 'cargo', 'allocation', 'allocations']);
        $relations = ['allocation:id,node_id,server_id,bind_ip,port,ip_alias'];

        if (in_array('node', $includes, true)) {
            $relations[] = 'node:id,name,fqdn,sftp_port,status,last_seen_at';
        }

        if (in_array('cargo', $includes, true)) {
            $relations[] = 'cargo:id,name,slug,docker_images';
        }

        if (in_array('allocations', $includes, true)) {
            $relations[] = 'allocations:id,node_id,server_id,bind_ip,port,ip_alias';
        }

        $server->loadMissing($relations);

        return $this->resourceResponse(
            'server',
            ClientServerResource::transform(
                $server,
                $request->user()?->id,
                $this->effectiveServerPermissions($request, $server),
            ),
        );
    }

    public function websocket(Request $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_CONTROL_CONSOLE);

        $permissions = $this->effectiveServerPermissions($request, $server);

        if ($permissions !== ['*']) {
            $hasAllPowerSignals = in_array(ServerUser::PERMISSION_CONTROL_START, $permissions, true)
                && in_array(ServerUser::PERMISSION_CONTROL_STOP, $permissions, true)
                && in_array(ServerUser::PERMISSION_CONTROL_RESTART, $permissions, true)
                && in_array(ServerUser::PERMISSION_CONTROL_KILL, $permissions, true);

            if ($hasAllPowerSignals) {
                $permissions[] = ServerUser::PERMISSION_POWER;
            }
        }

        try {
            $payload = $this->serverWebsocketTokenService->issue($server, $permissions);
        } catch (InvalidArgumentException $exception) {
            return $this->errorResponse(
                'DaemonUnavailable',
                Response::HTTP_UNPROCESSABLE_ENTITY,
                $exception->getMessage(),
            );
        }

        return $this->resourceResponse('websocket_credentials', $payload);
    }

    public function power(StoreServerPowerRequest $request, Server $server): JsonResponse
    {
        $signal = (string) $request->validated('signal');

        if ($signal === ServerPowerState::REINSTALL) {
            $this->authorizeApiServerOwnerOrAdmin(
                $request,
                $server,
                'control.reinstall',
                'Only the server owner or an administrator can reinstall a server.',
            );
        } else {
            $requiredPermission = ServerUser::permissionForPowerSignal($signal);

            abort_if($requiredPermission === null, Response::HTTP_FORBIDDEN, 'Unknown power signal.');

            $this->authorizeApiServerAccess($request, $server, $requiredPermission);
        }

        $this->auditContext->put([
            'server_id' => $server->id,
            'server_name' => $server->name,
            'signal' => $signal,
        ]);

        try {
            $server = $this->serverPowerService->dispatch($server, $signal);
        } catch (InvalidArgumentException $exception) {
            return $this->errorResponse(
                'DaemonPowerError',
                Response::HTTP_UNPROCESSABLE_ENTITY,
                $exception->getMessage(),
            );
        }

        return $this->resourceResponse('power_action', [
            'ok' => true,
            'server' => [
                'id' => $server->id,
                'status' => $server->status,
                'allowed_actions' => ServerPowerState::mapFor($server->status),
            ],
        ]);
    }
}
