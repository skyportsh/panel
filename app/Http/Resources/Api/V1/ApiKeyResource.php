<?php

namespace App\Http\Resources\Api\V1;

use App\Models\ApiKey;

class ApiKeyResource
{
    /**
     * @return array<string, mixed>
     */
    public static function transform(ApiKey $apiKey): array
    {
        $payload = [
            'id' => $apiKey->id,
            'type' => $apiKey->type,
            'identifier' => $apiKey->identifier,
            'masked_token' => $apiKey->maskedToken(),
            'name' => $apiKey->name,
            'permissions' => $apiKey->permissionList(),
            'allowed_ips' => $apiKey->allowed_ips,
            'allowed_servers' => $apiKey->type === ApiKey::TYPE_CLIENT ? $apiKey->allowed_servers : null,
            'rate_limit' => $apiKey->rate_limit,
            'is_active' => $apiKey->isActive(),
            'is_expired' => $apiKey->isExpired(),
            'is_revoked' => $apiKey->isRevoked(),
            'expires_at' => $apiKey->expires_at?->toIso8601String(),
            'last_used_at' => $apiKey->last_used_at?->toIso8601String(),
            'last_used_ip' => $apiKey->last_used_ip,
            'revoked_at' => $apiKey->revoked_at?->toIso8601String(),
            'created_at' => $apiKey->created_at?->toIso8601String(),
            'updated_at' => $apiKey->updated_at?->toIso8601String(),
        ];

        if ($apiKey->relationLoaded('user') && $apiKey->user !== null) {
            $payload['user'] = [
                'id' => $apiKey->user->id,
                'name' => $apiKey->user->name,
                'email' => $apiKey->user->email,
                'is_admin' => (bool) $apiKey->user->is_admin,
            ];
        }

        return $payload;
    }
}
