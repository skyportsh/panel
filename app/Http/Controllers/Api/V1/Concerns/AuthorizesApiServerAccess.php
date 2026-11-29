<?php

namespace App\Http\Controllers\Api\V1\Concerns;

use App\Http\Controllers\Client\Concerns\AuthorizesServerAccess;
use App\Models\ApiKey;
use App\Models\Server;
use App\Models\ServerUser;
use App\Services\Api\ApiPermissionRegistry;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

trait AuthorizesApiServerAccess
{
    use AuthorizesServerAccess;

    protected function apiKey(Request $request): ApiKey
    {
        /** @var ApiKey|null $apiKey */
        $apiKey = $request->attributes->get('api_key');

        abort_unless($apiKey instanceof ApiKey, Response::HTTP_UNAUTHORIZED, 'API authentication required.');

        return $apiKey;
    }

    /**
     * Enforce intersection of User access, API key server allowlist, and API key permission.
     */
    protected function authorizeApiServerAccess(
        Request $request,
        Server $server,
        string $requiredPermission,
    ): void {
        $apiKey = $this->apiKey($request);

        abort_unless(
            $apiKey->allowsServer($server->id),
            Response::HTTP_FORBIDDEN,
            'This API key is not authorized to access this server.',
        );

        abort_unless(
            $apiKey->hasPermission($requiredPermission),
            Response::HTTP_FORBIDDEN,
            sprintf('This API key lacks the required permission (%s).', $requiredPermission),
        );

        $userLevelPermission = match ($requiredPermission) {
            'server.read' => null,
            'control.reinstall' => ServerUser::PERMISSION_CONTROL_START,
            default => $requiredPermission,
        };

        $this->authorizeServerAccess($request, $server, $userLevelPermission);
    }

    /**
     * Enforce owner/admin requirement PLUS API key scope & permission.
     */
    protected function authorizeApiServerOwnerOrAdmin(
        Request $request,
        Server $server,
        string $requiredPermission,
        string $message = 'Only the server owner or an administrator can perform this action.',
    ): void {
        $apiKey = $this->apiKey($request);

        abort_unless(
            $apiKey->allowsServer($server->id),
            Response::HTTP_FORBIDDEN,
            'This API key is not authorized to access this server.',
        );

        abort_unless(
            $apiKey->hasPermission($requiredPermission),
            Response::HTTP_FORBIDDEN,
            sprintf('This API key lacks the required permission (%s).', $requiredPermission),
        );

        $this->authorizeOwnerOrAdmin($request, $server, $message);
    }

    protected function hasEffectiveServerPermission(
        Request $request,
        Server $server,
        string $permission,
    ): bool {
        $apiKey = $this->apiKey($request);

        if (! $apiKey->allowsServer($server->id) || ! $apiKey->hasPermission($permission)) {
            return false;
        }

        return $this->hasServerPermission($request, $server, $permission);
    }

    /**
     * Compute the effective server permissions as the intersection of user access and API key permissions.
     *
     * @return list<string>
     */
    protected function effectiveServerPermissions(Request $request, Server $server): array
    {
        $apiKey = $this->apiKey($request);

        if (! $apiKey->allowsServer($server->id)) {
            return [];
        }

        $userPermissions = $this->resolveServerPermissions($request, $server);
        $registry = app(ApiPermissionRegistry::class);
        $keyPermissions = $registry->expandGrantedPermissions(
            ApiKey::TYPE_CLIENT,
            $apiKey->permissionList(),
        );

        if ($userPermissions === ['*']) {
            if (in_array('*', $apiKey->permissionList(), true)) {
                return ['*'];
            }

            return array_values(array_intersect(
                $keyPermissions,
                ServerUser::availablePermissions(),
            ));
        }

        return array_values(array_intersect($userPermissions, $keyPermissions));
    }
}
