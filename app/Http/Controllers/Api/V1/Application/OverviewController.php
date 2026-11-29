<?php

namespace App\Http\Controllers\Api\V1\Application;

use App\Http\Controllers\Api\V1\Concerns\FormatsApiResponses;
use App\Http\Controllers\Controller;
use App\Models\ApiKey;
use App\Models\Cargo;
use App\Models\Location;
use App\Models\Node;
use App\Models\Server;
use App\Models\User;
use App\Services\Api\ApiPermissionRegistry;
use App\Services\PanelVersionService;
use Illuminate\Http\JsonResponse;
use Illuminate\Support\Facades\Schema;

class OverviewController extends Controller
{
    use FormatsApiResponses;

    public function __construct(
        private PanelVersionService $panelVersionService,
        private ApiPermissionRegistry $permissionRegistry,
    ) {}

    public function show(): JsonResponse
    {
        $hasServers = Schema::hasTable('servers');
        $hasNodes = Schema::hasTable('nodes');

        $nodesSummary = $hasNodes
            ? Node::query()
                ->select(['id', 'name', 'fqdn', 'status', 'last_seen_at'])
                ->get()
                ->map(fn (Node $node): array => [
                    'id' => $node->id,
                    'name' => $node->name,
                    'fqdn' => $node->fqdn,
                    'status' => $node->status,
                    'online' => $node->isOnline(),
                    'last_seen_at' => $node->last_seen_at?->toIso8601String(),
                ])
                ->all()
            : [];

        return $this->resourceResponse('overview', [
            'version' => $this->panelVersionService->current(),
            'protocol_version' => $this->panelVersionService->protocol(),
            'commit' => $this->panelVersionService->commit(),
            'counts' => [
                'users' => User::query()->count(),
                'admins' => User::query()->where('is_admin', true)->count(),
                'nodes' => $hasNodes ? count($nodesSummary) : 0,
                'nodes_online' => collect($nodesSummary)->where('online', true)->count(),
                'locations' => Schema::hasTable('locations') ? Location::query()->count() : 0,
                'cargos' => Schema::hasTable('cargos') ? Cargo::query()->count() : 0,
                'servers' => $hasServers ? Server::query()->count() : 0,
                'api_keys' => Schema::hasTable('api_keys') ? ApiKey::query()->count() : 0,
            ],
            'allocated_resources' => [
                'memory_mib' => $hasServers ? (int) Server::query()->sum('memory_mib') : 0,
                'disk_mib' => $hasServers ? (int) Server::query()->sum('disk_mib') : 0,
            ],
            'nodes' => $nodesSummary,
        ]);
    }

    public function permissions(): JsonResponse
    {
        return $this->resourceResponse('permission_matrix', [
            'application' => [
                'groups' => $this->permissionRegistry->applicationPermissionGroups(),
                'available' => $this->permissionRegistry->availablePermissionsForType(ApiKey::TYPE_APPLICATION),
                'wildcards' => $this->permissionRegistry->wildcardTokensForType(ApiKey::TYPE_APPLICATION),
            ],
            'client' => [
                'groups' => $this->permissionRegistry->clientPermissionGroups(),
                'available' => $this->permissionRegistry->availablePermissionsForType(ApiKey::TYPE_CLIENT),
                'wildcards' => $this->permissionRegistry->wildcardTokensForType(ApiKey::TYPE_CLIENT),
            ],
        ]);
    }
}
