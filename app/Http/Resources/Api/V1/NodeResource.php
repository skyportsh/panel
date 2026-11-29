<?php

namespace App\Http\Resources\Api\V1;

use App\Models\Allocation;
use App\Models\Node;

class NodeResource
{
    /**
     * @return array<string, mixed>
     */
    public static function transform(Node $node): array
    {
        $payload = [
            'id' => $node->id,
            'location_id' => $node->location_id,
            'name' => $node->name,
            'fqdn' => $node->fqdn,
            'daemon_port' => $node->daemon_port,
            'sftp_port' => $node->sftp_port,
            'use_ssl' => $node->use_ssl,
            'status' => $node->status,
            'connection_status' => $node->connectionStatus(),
            'online' => $node->isOnline(),
            'daemon_uuid' => $node->daemon_uuid,
            'daemon_version' => $node->daemon_version,
            'enrolled_at' => $node->enrolled_at?->toIso8601String(),
            'last_seen_at' => $node->last_seen_at?->toIso8601String(),
            'created_at' => $node->created_at?->toIso8601String(),
            'updated_at' => $node->updated_at?->toIso8601String(),
        ];

        if (isset($node->servers_count)) {
            $payload['servers_count'] = (int) $node->servers_count;
        }

        if (isset($node->allocations_count)) {
            $payload['allocations_count'] = (int) $node->allocations_count;
        }

        if ($node->relationLoaded('location') && $node->location !== null) {
            $payload['location'] = LocationResource::transform($node->location);
        }

        if ($node->relationLoaded('allocations')) {
            $payload['allocations'] = $node->allocations
                ->sortBy('port')
                ->values()
                ->map(fn (Allocation $allocation): array => AllocationResource::transform($allocation))
                ->all();
        }

        return $payload;
    }
}
