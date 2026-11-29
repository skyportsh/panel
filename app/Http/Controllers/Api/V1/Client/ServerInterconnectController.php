<?php

namespace App\Http\Controllers\Api\V1\Client;

use App\Http\Controllers\Api\V1\Concerns\AuthorizesApiServerAccess;
use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\StoreInterconnectRequest;
use App\Http\Resources\Api\V1\InterconnectResource;
use App\Models\Interconnect;
use App\Models\Server;
use App\Models\ServerUser;
use App\Services\ServerInterconnectService;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

class ServerInterconnectController extends Controller
{
    use AuthorizesApiServerAccess;
    use FormatsApiResponses;

    public function __construct(
        private ServerInterconnectService $serverInterconnectService,
    ) {}

    public function index(Request $request, Server $server): JsonResponse
    {
        $apiKey = $this->apiKey($request);
        $hasKeyPerm = $apiKey->hasPermission('interconnect.read')
            || $apiKey->hasPermission(ServerUser::PERMISSION_SETTINGS_READ);

        abort_unless(
            $apiKey->allowsServer($server->id),
            Response::HTTP_FORBIDDEN,
            'This API key is not authorized to access this server.',
        );
        abort_unless(
            $hasKeyPerm,
            Response::HTTP_FORBIDDEN,
            'This API key lacks the required permission (interconnect.read or settings.read).',
        );

        $this->authorizeServerAccess($request, $server, ServerUser::PERMISSION_SETTINGS_READ);

        $interconnects = Interconnect::query()
            ->where('user_id', $server->user_id)
            ->where('node_id', $server->node_id)
            ->with('servers:id,name,status')
            ->orderBy('name')
            ->get();

        return $this->collectionResponse(
            $interconnects,
            'interconnect',
            fn (Interconnect $ic): array => InterconnectResource::transform($ic, $server->id),
        );
    }

    public function store(StoreInterconnectRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerOwnerOrAdmin(
            $request,
            $server,
            'interconnect.create',
            'Only the server owner or an administrator can manage interconnects.',
        );

        $interconnect = $this->serverInterconnectService->create(
            $server,
            $request->user(),
            $request->validated('name'),
        );

        return $this->resourceResponse(
            'interconnect',
            InterconnectResource::transform($interconnect, $server->id),
            Response::HTTP_CREATED,
        );
    }

    public function join(Request $request, Server $server, Interconnect $interconnect): JsonResponse
    {
        $this->authorizeApiServerOwnerOrAdmin(
            $request,
            $server,
            'interconnect.update',
            'Only the server owner or an administrator can manage interconnects.',
        );

        $alreadyMember = $this->serverInterconnectService->join($server, $request->user(), $interconnect);
        $interconnect->load('servers:id,name,status');

        return $this->resourceResponse(
            'interconnect',
            InterconnectResource::transform($interconnect, $server->id),
            Response::HTTP_OK,
            ['already_member' => $alreadyMember],
        );
    }

    public function leave(Request $request, Server $server, Interconnect $interconnect): JsonResponse
    {
        $this->authorizeApiServerOwnerOrAdmin(
            $request,
            $server,
            'interconnect.update',
            'Only the server owner or an administrator can manage interconnects.',
        );

        $deletedEmpty = $this->serverInterconnectService->leave($server, $request->user(), $interconnect);

        return $this->resourceResponse('interconnect_membership', [
            'interconnect_id' => $interconnect->id,
            'server_id' => $server->id,
            'deleted_empty_interconnect' => $deletedEmpty,
        ]);
    }

    public function addServer(Request $request, Server $server, Interconnect $interconnect): JsonResponse
    {
        $this->authorizeApiServerOwnerOrAdmin(
            $request,
            $server,
            'interconnect.update',
            'Only the server owner or an administrator can manage interconnects.',
        );

        $validated = $request->validate([
            'server_id' => ['required', 'integer', 'exists:servers,id'],
        ]);

        abort_unless(
            $this->apiKey($request)->allowsServer((int) $validated['server_id']),
            Response::HTTP_FORBIDDEN,
            'This API key is not authorized to access the target server.',
        );

        $result = $this->serverInterconnectService->addServer(
            $server,
            $request->user(),
            $interconnect,
            (int) $validated['server_id'],
        );

        $interconnect->load('servers:id,name,status');

        return $this->resourceResponse(
            'interconnect',
            InterconnectResource::transform($interconnect, $server->id),
            Response::HTTP_OK,
            ['already_member' => $result['alreadyMember']],
        );
    }

    public function removeServer(Request $request, Server $server, Interconnect $interconnect): JsonResponse
    {
        $this->authorizeApiServerOwnerOrAdmin(
            $request,
            $server,
            'interconnect.update',
            'Only the server owner or an administrator can manage interconnects.',
        );

        $validated = $request->validate([
            'server_id' => ['required', 'integer', 'exists:servers,id'],
        ]);

        abort_unless(
            $this->apiKey($request)->allowsServer((int) $validated['server_id']),
            Response::HTTP_FORBIDDEN,
            'This API key is not authorized to access the target server.',
        );

        $deletedEmpty = $this->serverInterconnectService->removeServer(
            $server,
            $request->user(),
            $interconnect,
            (int) $validated['server_id'],
        );

        return $this->resourceResponse('interconnect_membership', [
            'interconnect_id' => $interconnect->id,
            'removed_server_id' => (int) $validated['server_id'],
            'deleted_empty_interconnect' => $deletedEmpty,
        ]);
    }

    public function destroy(Request $request, Server $server, Interconnect $interconnect): JsonResponse
    {
        $this->authorizeApiServerOwnerOrAdmin(
            $request,
            $server,
            'interconnect.delete',
            'Only the server owner or an administrator can manage interconnects.',
        );

        $this->serverInterconnectService->delete($server, $request->user(), $interconnect);

        return $this->emptyResponse();
    }
}
