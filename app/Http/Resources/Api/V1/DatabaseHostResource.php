<?php

namespace App\Http\Resources\Api\V1;

use App\Models\DatabaseHost;
use App\Models\ServerDatabase;

class DatabaseHostResource
{
    /**
     * @return array<string, mixed>
     */
    public static function transform(DatabaseHost $host, bool $forClient = false): array
    {
        $payload = [
            'id' => $host->id,
            'name' => $host->name,
            'host' => $host->host,
            'port' => $host->port,
            'max_databases' => $host->max_databases,
            'node_id' => $host->node_id,
        ];

        if (isset($host->databases_count)) {
            $payload['databases_count'] = (int) $host->databases_count;
            $payload['has_capacity'] = $host->hasCapacity((int) $host->databases_count);
        }

        if (! $forClient) {
            $payload['username'] = $host->username;
            $payload['created_at'] = $host->created_at?->toIso8601String();
            $payload['updated_at'] = $host->updated_at?->toIso8601String();

            if ($host->relationLoaded('node')) {
                $payload['node'] = $host->node !== null ? [
                    'id' => $host->node->id,
                    'name' => $host->node->name,
                ] : null;
            }

            if ($host->relationLoaded('databases')) {
                $payload['databases'] = $host->databases
                    ->map(fn (ServerDatabase $db): array => [
                        'id' => $db->id,
                        'server_id' => $db->server_id,
                        'name' => $db->name,
                        'database' => $db->database,
                        'username' => $db->username,
                        'remote' => $db->remote,
                        'created_at' => $db->created_at?->toIso8601String(),
                    ])
                    ->values()
                    ->all();
            }
        }

        return $payload;
    }
}
