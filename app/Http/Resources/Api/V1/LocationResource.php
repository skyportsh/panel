<?php

namespace App\Http\Resources\Api\V1;

use App\Models\Location;

class LocationResource
{
    /**
     * @return array<string, mixed>
     */
    public static function transform(Location $location): array
    {
        $payload = [
            'id' => $location->id,
            'name' => $location->name,
            'country' => $location->country,
            'created_at' => $location->created_at?->toIso8601String(),
            'updated_at' => $location->updated_at?->toIso8601String(),
        ];

        if (isset($location->nodes_count)) {
            $payload['nodes_count'] = (int) $location->nodes_count;
        }

        return $payload;
    }
}
