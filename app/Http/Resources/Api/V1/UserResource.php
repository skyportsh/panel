<?php

namespace App\Http\Resources\Api\V1;

use App\Models\ApiKey;
use App\Models\User;

class UserResource
{
    /**
     * @return array<string, mixed>
     */
    public static function transform(User $user): array
    {
        $payload = [
            'id' => $user->id,
            'name' => $user->name,
            'email' => $user->email,
            'is_admin' => (bool) $user->is_admin,
            'is_suspended' => $user->isSuspended(),
            'suspended_at' => $user->suspended_at?->toIso8601String(),
            'email_verified_at' => $user->email_verified_at?->toIso8601String(),
            'two_factor_enabled' => $user->two_factor_confirmed_at !== null,
            'created_at' => $user->created_at?->toIso8601String(),
            'updated_at' => $user->updated_at?->toIso8601String(),
        ];

        if (isset($user->servers_count)) {
            $payload['servers_count'] = (int) $user->servers_count;
        }

        if (isset($user->api_keys_count)) {
            $payload['api_keys_count'] = (int) $user->api_keys_count;
        }

        if ($user->relationLoaded('apiKeys')) {
            $payload['api_keys'] = $user->apiKeys
                ->map(fn (ApiKey $key): array => [
                    'id' => $key->id,
                    'type' => $key->type,
                    'identifier' => $key->identifier,
                    'masked_token' => $key->maskedToken(),
                    'name' => $key->name,
                    'is_active' => $key->isActive(),
                    'last_used_at' => $key->last_used_at?->toIso8601String(),
                ])
                ->values()
                ->all();
        }

        return $payload;
    }
}
