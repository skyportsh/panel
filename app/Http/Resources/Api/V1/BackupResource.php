<?php

namespace App\Http\Resources\Api\V1;

use App\Models\Backup;

class BackupResource
{
    /**
     * @return array<string, mixed>
     */
    public static function transform(Backup $backup): array
    {
        return [
            'id' => $backup->id,
            'server_id' => $backup->server_id,
            'name' => $backup->name,
            'uuid' => $backup->uuid,
            'size_bytes' => $backup->size_bytes,
            'checksum' => $backup->checksum,
            'status' => $backup->status,
            'error' => $backup->error,
            'completed_at' => $backup->completed_at?->toIso8601String(),
            'created_at' => $backup->created_at?->toIso8601String(),
            'updated_at' => $backup->updated_at?->toIso8601String(),
        ];
    }
}
