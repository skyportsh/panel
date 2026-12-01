<?php

namespace App\Http\Resources\Api\V1;

use App\Models\Allocation;
use App\Models\Server;

class ApplicationServerResource
{
    /**
     * @return array<string, mixed>
     */
    public static function transform(Server $server): array
    {
        $payload = [
            'id' => $server->id,
            'name' => $server->name,
            'status' => $server->status,
            'user_id' => $server->user_id,
            'node_id' => $server->node_id,
            'cargo_id' => $server->cargo_id,
            'allocation_id' => $server->allocation_id,
            'memory_mib' => $server->memory_mib,
            'cpu_limit' => $server->cpu_limit,
            'disk_mib' => $server->disk_mib,
            'backup_limit' => $server->backup_limit,
            'allocation_limit' => $server->allocation_limit,
            'database_limit' => $server->database_limit ?? 0,
            'docker_image' => $server->docker_image,
            'docker_image_override' => $server->docker_image_override,
            'startup_command_override' => $server->startup_command_override,
            'variables' => (object) ($server->variables ?? []),
            'last_error' => $server->last_error,
            'created_at' => $server->created_at?->toIso8601String(),
            'updated_at' => $server->updated_at?->toIso8601String(),
        ];

        if (isset($server->databases_count)) {
            $payload['databases_count'] = (int) $server->databases_count;
        }

        if ($server->relationLoaded('allocation')) {
            $payload['allocation'] = $server->allocation !== null
                ? AllocationResource::transform($server->allocation, true)
                : null;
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

        if ($server->relationLoaded('user') && $server->user !== null) {
            $payload['user'] = [
                'id' => $server->user->id,
                'name' => $server->user->name,
                'email' => $server->user->email,
            ];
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
                'startup_command' => $server->cargo->startup_command,
            ];
        }

        if ($server->relationLoaded('activeTransfer')) {
            $payload['active_transfer'] = $server->activeTransfer !== null ? [
                'id' => $server->activeTransfer->id,
                'status' => $server->activeTransfer->status,
                'progress' => $server->activeTransfer->progress,
                'source_node_id' => $server->activeTransfer->source_node_id,
                'target_node_id' => $server->activeTransfer->target_node_id,
                'target_allocation_id' => $server->activeTransfer->target_allocation_id,
            ] : null;
        }

        return $payload;
    }
}
