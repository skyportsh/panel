<?php

namespace App\Http\Controllers\Api\V1\Client;

use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Models\ApiKey;
use App\Services\Api\ApiPermissionRegistry;
use Illuminate\Http\JsonResponse;

class PermissionController extends Controller
{
    use FormatsApiResponses;

    public function __construct(
        private ApiPermissionRegistry $permissionRegistry,
    ) {}

    public function index(): JsonResponse
    {
        return $this->resourceResponse('permission_matrix', [
            'client' => [
                'groups' => $this->permissionRegistry->clientPermissionGroups(),
                'available' => $this->permissionRegistry->availablePermissionsForType(ApiKey::TYPE_CLIENT),
                'wildcards' => $this->permissionRegistry->wildcardTokensForType(ApiKey::TYPE_CLIENT),
            ],
        ]);
    }
}
