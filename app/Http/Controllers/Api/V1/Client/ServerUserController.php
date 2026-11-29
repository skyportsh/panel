<?php

namespace App\Http\Controllers\Api\V1\Client;

use App\Http\Controllers\Api\V1\Concerns\AuthorizesApiServerAccess;
use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Http\Requests\Client\StoreServerUserRequest;
use App\Http\Requests\Client\UpdateServerUserRequest;
use App\Http\Resources\Api\V1\ServerUserResource;
use App\Models\Server;
use App\Models\ServerUser;
use App\Services\ServerSubuserService;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\ValidationException;
use Symfony\Component\HttpFoundation\Response;

class ServerUserController extends Controller
{
    use AuthorizesApiServerAccess;
    use FormatsApiResponses;

    public function __construct(
        private ServerSubuserService $serverSubuserService,
    ) {}

    public function index(Request $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_USER_READ);

        $query = $server->serverUsers()
            ->with('user:id,email')
            ->orderByDesc('id');

        return $this->collectionResponse(
            $this->paginateQuery($query, $request),
            'subuser',
            fn (ServerUser $serverUser): array => ServerUserResource::transform($serverUser),
        );
    }

    public function store(StoreServerUserRequest $request, Server $server): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_USER_READ);
        $this->authorizeApiServerOwnerOrAdmin(
            $request,
            $server,
            'user.create',
            'Only the server owner or an admin can manage users.',
        );

        $validated = $request->validated();
        $result = $this->serverSubuserService->add(
            $server,
            $request->user(),
            $validated['email'],
            $validated['permissions'],
        );

        if ($result['error'] !== null || $result['serverUser'] === null) {
            throw ValidationException::withMessages([
                'email' => (string) ($result['error'] ?? 'Could not add subuser.'),
            ]);
        }

        return $this->resourceResponse(
            'subuser',
            ServerUserResource::transform($result['serverUser']),
            Response::HTTP_CREATED,
            ['message' => 'Subuser permissions saved. If an account matches this email address, access has been granted.'],
        );
    }

    public function update(UpdateServerUserRequest $request, Server $server, ServerUser $serverUser): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_USER_READ);
        $this->authorizeApiServerOwnerOrAdmin(
            $request,
            $server,
            'user.update',
            'Only the server owner or an admin can manage users.',
        );
        abort_unless($serverUser->server_id === $server->id, Response::HTTP_NOT_FOUND, 'The requested subuser could not be found.');

        $updated = $this->serverSubuserService->update(
            $server,
            $serverUser,
            $request->validated('permissions'),
        );

        return $this->resourceResponse('subuser', ServerUserResource::transform($updated));
    }

    public function destroy(Request $request, Server $server, ServerUser $serverUser): JsonResponse
    {
        $this->authorizeApiServerAccess($request, $server, ServerUser::PERMISSION_USER_READ);
        $this->authorizeApiServerOwnerOrAdmin(
            $request,
            $server,
            'user.delete',
            'Only the server owner or an admin can manage users.',
        );
        abort_unless($serverUser->server_id === $server->id, Response::HTTP_NOT_FOUND, 'The requested subuser could not be found.');

        $this->serverSubuserService->remove($server, $serverUser);

        return $this->emptyResponse();
    }
}
