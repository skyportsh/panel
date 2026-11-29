<?php

namespace App\Http\Resources\Api\V1;

use App\Models\Cargo;

class CargoResource
{
    /**
     * @return array<string, mixed>
     */
    public static function transform(Cargo $cargo, bool $includeDefinition = true): array
    {
        $payload = [
            'id' => $cargo->id,
            'name' => $cargo->name,
            'slug' => $cargo->slug,
            'author' => $cargo->author,
            'description' => $cargo->description,
            'source_type' => $cargo->source_type,
            'docker_images' => $cargo->docker_images ?? [],
            'docker_images_count' => count($cargo->docker_images ?? []),
            'variables' => $cargo->variables ?? [],
            'variables_count' => count($cargo->variables ?? []),
            'startup_command' => $cargo->startup_command,
            'requires_privileged' => (bool) $cargo->requires_privileged,
            'created_at' => $cargo->created_at?->toIso8601String(),
            'updated_at' => $cargo->updated_at?->toIso8601String(),
        ];

        if ($includeDefinition) {
            $payload['definition'] = $cargo->definition;
            $payload['cargofile'] = $cargo->cargofile;
        }

        if (isset($cargo->servers_count)) {
            $payload['servers_count'] = (int) $cargo->servers_count;
        }

        return $payload;
    }
}
