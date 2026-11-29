<?php

namespace App\Http\Resources\Api\V1;

use App\Models\Interconnect;
use App\Models\Server;

class InterconnectResource
{
    /**
     * @return array<string, mixed>
     */
    public static function transform(Interconnect $interconnect, ?int $currentServerId = null): array
    {
        $servers = $interconnect->relationLoaded('servers')
            ? $interconnect->servers->map(fn (Server $server): array => [
                'id' => $server->id,
                'name' => $server->name,
                'status' => $server->status,
            ])->values()->all()
            : [];

        $payload = [
            'id' => $interconnect->id,
            'node_id' => $interconnect->node_id,
            'name' => $interconnect->name,
            'servers' => $servers,
            'created_at' => $interconnect->created_at?->toIso8601String(),
            'updated_at' => $interconnect->updated_at?->toIso8601String(),
        ];

        if ($currentServerId !== null && $interconnect->relationLoaded('servers')) {
            $payload['is_member'] = $interconnect->servers->contains('id', $currentServerId);
        }

        return $payload;
    }
}
