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
     *     parent_id?: int|null,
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

        $parentId = isset($attributes['parent_id']) ? (int) $attributes['parent_id'] : null;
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
            $parentId,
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
                'parent_id' => $parentId,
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

        Cache::forget(self::negativeCacheKey($type, $identifier));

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

        $descendants = $this->collectDescendantKeys([$apiKey->id]);

        DB::transaction(function () use ($apiKey, $updates, $attributes, $descendants): void {
            $apiKey->update($updates);

            if (array_key_exists('revoked', $attributes) && (bool) $attributes['revoked'] && $descendants !== []) {
                $descendantIds = array_map(static fn (ApiKey $child): int => $child->id, $descendants);

                ApiKey::query()
                    ->whereIn('id', $descendantIds)
                    ->whereNull('revoked_at')
                    ->update(['revoked_at' => $updates['revoked_at']]);
            }
        });

        $this->flushCacheForKeys([$apiKey, ...$descendants]);

        return $apiKey->fresh() ?? $apiKey;
    }

    public function delete(ApiKey $apiKey): void
    {
        $descendants = $this->collectDescendantKeys([$apiKey->id]);

        DB::transaction(function () use ($apiKey, $descendants): void {
            if ($descendants !== []) {
                $descendantIds = array_reverse(array_map(
                    static fn (ApiKey $child): int => $child->id,
                    $descendants,
                ));

                ApiKey::query()->whereIn('id', $descendantIds)->delete();
            }

            $apiKey->delete();
        });

        $this->flushCacheForKeys([$apiKey, ...$descendants]);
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

        $rootKeys = $query->get(['id', 'type', 'identifier', 'token_hash'])->all();

        if ($rootKeys === []) {
            return 0;
        }

        $rootIds = array_map(static fn (ApiKey $key): int => $key->id, $rootKeys);
        $descendants = $this->collectDescendantKeys($rootIds);

        $deleted = DB::transaction(function () use ($rootIds, $descendants): int {
            if ($descendants !== []) {
                $descendantIds = array_values(array_diff(
                    array_reverse(array_map(static fn (ApiKey $child): int => $child->id, $descendants)),
                    $rootIds,
                ));

                if ($descendantIds !== []) {
                    ApiKey::query()->whereIn('id', $descendantIds)->delete();
                }
            }

            return ApiKey::query()->whereIn('id', $rootIds)->delete();
        });

        $this->flushCacheForKeys([...$rootKeys, ...$descendants]);

        return $deleted;
    }

    public function flushCacheTree(ApiKey $apiKey): void
    {
        $descendants = $this->collectDescendantKeys([$apiKey->id]);

        $this->flushCacheForKeys([$apiKey, ...$descendants]);
    }

    public function flushCacheForKey(ApiKey $apiKey): void
    {
        $this->flushCacheForKeyRecord(
            (string) $apiKey->type,
            (string) $apiKey->identifier,
            (string) $apiKey->token_hash,
        );
    }

    public function flushCacheForKeyRecord(string $type, string $identifier, string $tokenHash): void
    {
        if ($tokenHash !== '') {
            Cache::forget(self::verifiedCacheKey($type, $identifier, $tokenHash));
        }

        Cache::forget(self::negativeCacheKey($type, $identifier));
    }

    /**
     * @param  iterable<int, ApiKey>  $keys
     */
    public function flushCacheForKeys(iterable $keys): void
    {
        foreach ($keys as $key) {
            $this->flushCacheForKey($key);
        }
    }

    public function flushCacheForIdentifier(string $identifier): void
    {
        $keys = ApiKey::query()
            ->where('identifier', $identifier)
            ->get(['id', 'type', 'identifier', 'token_hash']);

        foreach ($keys as $key) {
            $this->flushCacheForKey($key);
        }

        Cache::forget(self::negativeCacheKey(ApiKey::TYPE_CLIENT, $identifier));
        Cache::forget(self::negativeCacheKey(ApiKey::TYPE_APPLICATION, $identifier));
    }

    public function flushCacheForUser(User $user): void
    {
        $keys = $user->apiKeys()
            ->get(['id', 'type', 'identifier', 'token_hash'])
            ->all();

        if ($keys === []) {
            return;
        }

        $rootIds = array_map(static fn (ApiKey $key): int => $key->id, $keys);
        $descendants = $this->collectDescendantKeys($rootIds);

        $this->flushCacheForKeys([...$keys, ...$descendants]);
    }

    public static function verifiedCacheKey(string $type, string $identifier, string $tokenHash): string
    {
        return "api_key:v1:{$type}:{$identifier}:{$tokenHash}";
    }

    public static function negativeCacheKey(string $type, string $identifier): string
    {
        return "api_key:miss:v1:{$type}:{$identifier}";
    }

    /**
     * Collect all recursive descendant keys starting from the provided parent IDs.
     *
     * @param  list<int>  $parentIds
     * @return list<ApiKey>
     */
    public function collectDescendantKeys(array $parentIds): array
    {
        if ($parentIds === []) {
            return [];
        }

        $visited = array_fill_keys($parentIds, true);
        $frontier = $parentIds;
        $descendants = [];

        while ($frontier !== []) {
            $children = ApiKey::query()
                ->whereIn('parent_id', $frontier)
                ->get(['id', 'type', 'identifier', 'token_hash']);

            $nextFrontier = [];

            foreach ($children as $child) {
                if (isset($visited[$child->id])) {
                    continue;
                }

                $visited[$child->id] = true;
                $descendants[] = $child;
                $nextFrontier[] = $child->id;
            }

            $frontier = $nextFrontier;
        }

        return $descendants;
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

        // Empty allowlist must fail closed (`[]`) rather than expanding to `null` (any IP).
        return $clean;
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
