<?php

namespace App\Http\Controllers\Api\V1\Client;

use App\Http\Controllers\Api\V1\Concerns\AuthorizesApiServerAccess;
use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\StoreServerDatabaseRequest;
use App\Http\Resources\Api\V1\DatabaseHostResource;
use App\Http\Resources\Api\V1\ServerDatabaseResource;
use App\Models\DatabaseHost;
use App\Models\Server;
use App\Models\ServerDatabase;
use App\Models\ServerUser;
use App\Services\ServerDatabaseService;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

class ServerDatabaseController extends Controller
{
    use AuthorizesApiServerAccess;
    use FormatsApiResponses;

    public function __construct(
        private ServerDatabaseService $serverDatabaseService,
    ) {}

    public function index(Request $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_DATABASE_READ);

        $canViewPassword = $this->hasEffectiveServerPermission(
            $request,
            $server,
            ServerUser::PERMISSION_DATABASE_VIEW_PASSWORD,
        );

        $query = $server->databases()
            ->with('host:id,name,host,port')
            ->orderBy('id');

        return $this->collectionResponse(
            $this->paginateQuery($query, $request),
            'server_database',
            fn (ServerDatabase $database): array => ServerDatabaseResource::transform($database, $canViewPassword),
            [
                'database_limit' => $server->database_limit ?? 0,
                'can_view_password' => $canViewPassword,
            ],
        );
    }

    public function hosts(Request $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_DATABASE_READ);

        $hosts = DatabaseHost::query()
            ->where(function ($query) use ($server): void {
                $query->whereNull('node_id')
                    ->orWhere('node_id', $server->node_id);
            })
            ->withCount('databases')
            ->orderBy('name')
            ->get();

        return $this->collectionResponse(
            $hosts,
            'database_host',
            fn (DatabaseHost $host): array => DatabaseHostResource::transform($host, true),
        );
    }

    public function store(StoreServerDatabaseRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_DATABASE_CREATE);

        $database = $this->serverDatabaseService->create($server, $request->validated());
        $canViewPassword = $this->hasEffectiveServerPermission(
            $request,
            $server,
            ServerUser::PERMISSION_DATABASE_VIEW_PASSWORD,
        );

        return $this->resourceResponse(
            'server_database',
            ServerDatabaseResource::transform($database, $canViewPassword),
            Response::HTTP_CREATED,
        );
    }

    public function rotatePassword(
        Request $request,
        Server $server,
        ServerDatabase $database,
    ): JsonResponse {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_DATABASE_UPDATE);
        abort_unless($database->server_id === $server->id, Response::HTTP_NOT_FOUND, 'The requested database could not be found.');

        $updated = $this->serverDatabaseService->rotatePassword($server, $database);
        $canViewPassword = $this->hasEffectiveServerPermission(
            $request,
            $server,
            ServerUser::PERMISSION_DATABASE_VIEW_PASSWORD,
        );

        return $this->resourceResponse(
            'server_database',
            ServerDatabaseResource::transform($updated, $canViewPassword),
        );
    }

    public function destroy(
        Request $request,
        Server $server,
        ServerDatabase $database,
    ): JsonResponse {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_DATABASE_DELETE);
        abort_unless($database->server_id === $server->id, Response::HTTP_NOT_FOUND, 'The requested database could not be found.');

        $this->serverDatabaseService->delete($server, $database);

        return $this->emptyResponse();
    }
}
