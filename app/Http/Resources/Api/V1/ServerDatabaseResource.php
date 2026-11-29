<?php

namespace App\Http\Resources\Api\V1;

use App\Models\ServerDatabase;

class ServerDatabaseResource
{
    /**
     * @return array<string, mixed>
     */
    public static function transform(ServerDatabase $database, bool $canViewPassword = false): array
    {
        return [
            'id' => $database->id,
            'server_id' => $database->server_id,
            'database_host_id' => $database->database_host_id,
            'name' => $database->name,
            'database' => $database->database,
            'username' => $database->username,
            'remote' => $database->remote,
            'password' => $canViewPassword ? $database->password : null,
            'host' => $database->relationLoaded('host') && $database->host !== null ? [
                'id' => $database->host->id,
                'name' => $database->host->name,
                'host' => $database->host->host,
                'port' => $database->host->port,
            ] : null,
            'created_at' => $database->created_at?->toIso8601String(),
            'updated_at' => $database->updated_at?->toIso8601String(),
        ];
    }
}
