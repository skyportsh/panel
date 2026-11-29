<?php

namespace App\Http\Resources\Api\V1;

use App\Models\Allocation;
use App\Models\Server;
use App\Support\CargoRuntimeImage;
use App\Support\ServerPowerState;

class ClientServerResource
{
    /**
     * @param  list<string>|null  $effectivePermissions
     * @return array<string, mixed>
     */
    public static function transform(
        Server $server,
        ?int $viewerUserId = null,
        ?array $effectivePermissions = null,
    ): array {
        $payload = [
            'id' => $server->id,
            'name' => $server->name,
            'status' => $server->status,
            'is_owner' => $viewerUserId !== null && $server->user_id === $viewerUserId,
            'limits' => [
                'memory_mib' => $server->memory_mib,
                'cpu_limit' => $server->cpu_limit,
                'disk_mib' => $server->disk_mib,
            ],
            'feature_limits' => [
                'backup_limit' => $server->backup_limit,
                'allocation_limit' => $server->allocation_limit,
                'database_limit' => $server->database_limit ?? 0,
            ],
            'allowed_power_actions' => ServerPowerState::mapFor($server->status),
            'docker_image' => $server->docker_image,
            'last_error' => $server->last_error,
            'created_at' => $server->created_at?->toIso8601String(),
            'updated_at' => $server->updated_at?->toIso8601String(),
        ];

        if ($effectivePermissions !== null) {
            $payload['permissions'] = $effectivePermissions;
        }

        if ($server->relationLoaded('allocation') && $server->allocation !== null) {
            $payload['allocation'] = AllocationResource::transform($server->allocation, true);
        }

        if ($server->relationLoaded('node') && $server->node !== null) {
            $payload['node'] = [
                'id' => $server->node->id,
                'name' => $server->node->name,
                'fqdn' => $server->node->fqdn,
                'sftp_port' => $server->node->sftp_port,
                'online' => $server->node->isOnline(),
            ];
        }

        if ($server->relationLoaded('cargo') && $server->cargo !== null) {
            $payload['cargo'] = [
                'id' => $server->cargo->id,
                'name' => $server->cargo->name,
                'slug' => $server->cargo->slug,
                'effective_docker_image' => CargoRuntimeImage::resolve(
                    $server->cargo->docker_images,
                    $server->docker_image,
                ),
            ];
        }

        if ($server->relationLoaded('allocations')) {
            $payload['allocations'] = $server->allocations
                ->map(fn (Allocation $allocation): array => AllocationResource::transform(
                    $allocation,
                    $allocation->id === $server->allocation_id,
                ))
                ->values()
                ->all();
        }

        return $payload;
    }
}
