<?php

namespace App\Http\Resources\Api\V1;

use App\Models\Allocation;

class AllocationResource
{
    /**
     * @return array<string, mixed>
     */
    public static function transform(Allocation $allocation, ?bool $isPrimary = null): array
    {
        $isAssigned = $allocation->server_id !== null
            || ($allocation->relationLoaded('server') && $allocation->server !== null);

        $payload = [
            'id' => $allocation->id,
            'node_id' => $allocation->node_id,
            'server_id' => $allocation->server_id,
            'bind_ip' => $allocation->bind_ip,
            'port' => $allocation->port,
            'ip_alias' => $allocation->ip_alias,
            'is_assigned' => $isAssigned,
            'created_at' => $allocation->created_at?->toIso8601String(),
            'updated_at' => $allocation->updated_at?->toIso8601String(),
        ];

        if ($isPrimary !== null) {
            $payload['is_primary'] = $isPrimary;
        }

        return $payload;
    }
}
