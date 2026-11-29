<?php

namespace App\Services\Api;

use App\Models\ApiKey;
use App\Models\User;
use Carbon\CarbonInterface;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Str;
use InvalidArgumentException;

class ApiKeyService
{
    public function __construct(
        private ApiPermissionRegistry $permissionRegistry,
    ) {}

    /**
     * @param  array{
     *     name: string,
     *     permissions: list<string>,
     *     allowed_ips?: list<string>|null,
     *     allowed_servers?: list<int>|null,
     *     rate_limit?: int|null,
     *     expires_at?: CarbonInterface|string|null
     * }  $attributes
     * @return array{apiKey: ApiKey, plainTextToken: string}
     */
    public function create(User $user, string $type, array $attributes): array
    {
        if (! in_array($type, [ApiKey::TYPE_CLIENT, ApiKey::TYPE_APPLICATION], true)) {
            throw new InvalidArgumentException('Invalid API key type.');
        }

        if ($type === ApiKey::TYPE_APPLICATION && ! $user->is_admin) {
            throw new InvalidArgumentException('Application API keys may only be issued for administrator accounts.');
        }

        $permissions = $this->normalizePermissions($type, $attributes['permissions']);
        $allowedIps = $this->normalizeAllowedIps($attributes['allowed_ips'] ?? null);
        $allowedServers = $type === ApiKey::TYPE_CLIENT
            ? $this->normalizeAllowedServers($attributes['allowed_servers'] ?? null)
            : null;
        $rateLimit = isset($attributes['rate_limit']) ? (int) $attributes['rate_limit'] : null;

        $identifier = Str::random(ApiKey::IDENTIFIER_LENGTH);
        $secret = Str::random(ApiKey::SECRET_LENGTH);
        $prefix = $type === ApiKey::TYPE_APPLICATION
            ? ApiKey::PREFIX_APPLICATION
            : ApiKey::PREFIX_CLIENT;
        $plainTextToken = "{$prefix}{$identifier}_{$secret}";

        $apiKey = DB::transaction(function () use (
            $user,
            $type,
            $identifier,
            $secret,
            $attributes,
            $permissions,
            $allowedIps,
            $allowedServers,
            $rateLimit,
        ): ApiKey {
            return ApiKey::query()->create([
                'user_id' => $user->id,
                'type' => $type,
                'identifier' => $identifier,
                'token_hash' => hash('sha256', $secret),
                'name' => trim($attributes['name']),
                'permissions' => $permissions,
                'allowed_ips' => $allowedIps,
                'allowed_servers' => $allowedServers,
                'rate_limit' => $rateLimit,
                'expires_at' => $attributes['expires_at'] ?? null,
            ]);
        });

        return [
            'apiKey' => $apiKey,
            'plainTextToken' => $plainTextToken,
        ];
    }

    /**
     * @param  array<string, mixed>  $attributes
     */
    public function update(ApiKey $apiKey, array $attributes): ApiKey
    {
        $updates = [];

        if (array_key_exists('name', $attributes)) {
            $updates['name'] = trim((string) $attributes['name']);
        }

        if (array_key_exists('permissions', $attributes) && is_array($attributes['permissions'])) {
            $updates['permissions'] = $this->normalizePermissions($apiKey->type, $attributes['permissions']);
        }

        if (array_key_exists('allowed_ips', $attributes)) {
            $updates['allowed_ips'] = $this->normalizeAllowedIps($attributes['allowed_ips']);
        }

        if ($apiKey->type === ApiKey::TYPE_CLIENT && array_key_exists('allowed_servers', $attributes)) {
            $updates['allowed_servers'] = $this->normalizeAllowedServers($attributes['allowed_servers']);
        }

        if (array_key_exists('rate_limit', $attributes)) {
            $updates['rate_limit'] = $attributes['rate_limit'] !== null
                ? (int) $attributes['rate_limit']
                : null;
        }

        if (array_key_exists('expires_at', $attributes)) {
            $updates['expires_at'] = $attributes['expires_at'];
        }

        if (array_key_exists('revoked', $attributes)) {
            $updates['revoked_at'] = $attributes['revoked'] ? ($apiKey->revoked_at ?? now()) : null;
        }

        $apiKey->update($updates);
        $this->flushCacheForIdentifier($apiKey->identifier);

        return $apiKey->fresh() ?? $apiKey;
    }

    public function delete(ApiKey $apiKey): void
    {
        $identifier = $apiKey->identifier;
        $apiKey->delete();
        $this->flushCacheForIdentifier($identifier);
    }

    /**
     * @param  array<int, int|string>  $ids
     */
    public function bulkDelete(array $ids, ?User $scopedUser = null): int
    {
        $normalizedIds = collect($ids)
            ->map(static fn (int|string $id): int => (int) $id)
            ->unique()
            ->values()
            ->all();

        if ($normalizedIds === []) {
            return 0;
        }

        $query = ApiKey::query()->whereIn('id', $normalizedIds);

        if ($scopedUser !== null) {
            $query->where('user_id', $scopedUser->id);
        }

        $identifiers = (clone $query)->pluck('identifier')->all();
        $deleted = $query->delete();

        foreach ($identifiers as $identifier) {
            $this->flushCacheForIdentifier((string) $identifier);
        }

        return $deleted;
    }

    public function flushCacheForIdentifier(string $identifier): void
    {
        Cache::forget(self::cacheKey($identifier));
    }

    public function flushCacheForUser(User $user): void
    {
        $identifiers = $user->apiKeys()->pluck('identifier')->all();

        foreach ($identifiers as $identifier) {
            $this->flushCacheForIdentifier((string) $identifier);
        }
    }

    public static function cacheKey(string $identifier): string
    {
        return "api_key:v1:{$identifier}";
    }

    /**
     * @return array{type: string, identifier: string, secret: string}|null
     */
    public static function parseToken(string $rawToken): ?array
    {
        if (
            preg_match(
                '/\A(skp_(?:c|a)_)([A-Za-z0-9]{16})_([A-Za-z0-9]{48})\z/',
                trim($rawToken),
                $matches,
            ) !== 1
        ) {
            return null;
        }

        return [
            'type' => $matches[1] === ApiKey::PREFIX_APPLICATION
                ? ApiKey::TYPE_APPLICATION
                : ApiKey::TYPE_CLIENT,
            'identifier' => $matches[2],
            'secret' => $matches[3],
        ];
    }

    /**
     * @param  list<string>  $permissions
     * @return list<string>
     */
    private function normalizePermissions(string $type, array $permissions): array
    {
        $allowed = array_flip($this->permissionRegistry->allowedInputPermissionsForType($type));

        $normalized = [];
        foreach ($permissions as $permission) {
            if (is_string($permission) && isset($allowed[$permission])) {
                $normalized[$permission] = true;
            }
        }

        $result = array_keys($normalized);

        if ($result === []) {
            throw new InvalidArgumentException('At least one valid permission must be selected.');
        }

        return $result;
    }

    /**
     * @param  array<int, mixed>|null  $allowedIps
     * @return list<string>|null
     */
    private function normalizeAllowedIps(?array $allowedIps): ?array
    {
        if ($allowedIps === null) {
            return null;
        }

        $clean = array_values(array_unique(array_filter(
            array_map(
                static fn (mixed $ip): string => is_string($ip) ? trim($ip) : '',
                $allowedIps,
            ),
            static fn (string $ip): bool => $ip !== '',
        )));

        return $clean === [] ? null : $clean;
    }

    /**
     * @param  array<int, mixed>|null  $allowedServers
     * @return list<int>|null
     */
    private function normalizeAllowedServers(?array $allowedServers): ?array
    {
        if ($allowedServers === null) {
            return null;
        }

        $clean = array_values(array_unique(array_filter(
            array_map(static fn (mixed $id): int => (int) $id, $allowedServers),
            static fn (int $id): bool => $id > 0,
        )));

        return $clean;
    }
}
