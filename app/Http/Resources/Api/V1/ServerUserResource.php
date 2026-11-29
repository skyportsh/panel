<?php

namespace App\Http\Resources\Api\V1;

use App\Models\ServerUser;

class ServerUserResource
{
    /**
     * Strictly non-enumerating subuser representation (never expose user_id or user.name).
     *
     * @return array<string, mixed>
     */
    public static function transform(ServerUser $serverUser): array
    {
        return [
            'id' => $serverUser->id,
            'email' => $serverUser->effectiveEmail(),
            'permissions' => $serverUser->expandedPermissions(),
            'created_at' => $serverUser->created_at?->toIso8601String(),
            'updated_at' => $serverUser->updated_at?->toIso8601String(),
        ];
    }
}
