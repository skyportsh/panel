<?php

namespace App\Services\Api;

use App\Models\ApiKey;
use App\Models\User;
use Illuminate\Http\Request;
use Illuminate\Support\Arr;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\DB;

class ApiKeyAuthenticationService
{
    private const MAX_ANCESTOR_DEPTH = 16;

    public function __construct(
        private ApiPermissionRegistry $permissionRegistry,
    ) {}

    /**
     * Authenticate an incoming API request against the expected key scope ('client' or 'application').
     *
     * @return array{
     *     status: 'ok'|'missing'|'invalid'|'scope_mismatch'|'expired'|'revoked'|'suspended'|'forbidden_admin'|'forbidden_ip',
     *     apiKey: ?ApiKey,
     *     user: ?User,
     *     message: string
     * }
     */
    public function authenticate(Request $request, string $expectedScope): array
    {
        $bearer = $request->bearerToken();

        if (! is_string($bearer) || $bearer === '') {
            return [
                'status' => 'missing',
                'apiKey' => null,
                'user' => null,
                'message' => 'Missing Bearer API token.',
            ];
        }

        $parsed = ApiKeyService::parseToken($bearer);

        if ($parsed === null) {
            return [
                'status' => 'invalid',
                'apiKey' => null,
                'user' => null,
                'message' => 'Invalid API token format.',
            ];
        }

        if ($parsed['type'] !== $expectedScope) {
            $article = $expectedScope === ApiKey::TYPE_APPLICATION ? 'an' : 'a';

            return [
                'status' => 'scope_mismatch',
                'apiKey' => null,
                'user' => null,
                'message' => sprintf('This endpoint requires %s %s API key.', $article, $expectedScope),
            ];
        }

        $ttl = max(1, (int) config('api.cache_ttl_seconds', 60));
        $negativeTtl = max(1, (int) config('api.negative_cache_ttl_seconds', 5));
        $presentedHash = hash('sha256', $parsed['secret']);
        $verifiedCacheKey = ApiKeyService::verifiedCacheKey($expectedScope, $parsed['identifier'], $presentedHash);
        $negativeCacheKey = ApiKeyService::negativeCacheKey($expectedScope, $parsed['identifier']);

        $record = Cache::get($verifiedCacheKey);

        if (! is_array($record)) {
            if (Cache::get($negativeCacheKey) === true) {
                return [
                    'status' => 'invalid',
                    'apiKey' => null,
                    'user' => null,
                    'message' => 'Invalid API credentials.',
                ];
            }

            $model = ApiKey::query()
                ->with('user:id,name,email,is_admin,suspended_at,email_verified_at,two_factor_confirmed_at')
                ->where('identifier', $parsed['identifier'])
                ->where('type', $expectedScope)
                ->first();

            if (! $model || ! $model->user) {
                Cache::put($negativeCacheKey, true, now()->addSeconds($negativeTtl));

                return [
                    'status' => 'invalid',
                    'apiKey' => null,
                    'user' => null,
                    'message' => 'Invalid API credentials.',
                ];
            }

            if (
                $model->type !== $expectedScope
                || $model->type !== $parsed['type']
                || ! is_string($model->token_hash)
                || $model->token_hash === ''
                || ! hash_equals($model->token_hash, $presentedHash)
            ) {
                return [
                    'status' => 'invalid',
                    'apiKey' => null,
                    'user' => null,
                    'message' => 'Invalid API credentials.',
                ];
            }

            $resolved = $this->resolveEffectiveRecord($model);
            if ($resolved['failure'] !== null) {
                return $resolved['failure'];
            }

            $record = $resolved['record'];

            Cache::put($verifiedCacheKey, $record, $ttl);
        }

        if (
            ! is_array($record['api_key'] ?? null)
            || ! is_array($record['user'] ?? null)
            || ($record['api_key']['type'] ?? null) !== $expectedScope
            || ($record['api_key']['type'] ?? null) !== $parsed['type']
        ) {
            return [
                'status' => 'invalid',
                'apiKey' => null,
                'user' => null,
                'message' => 'Invalid API credentials.',
            ];
        }

        $user = (new User)->newFromBuilder($record['user']);
        $apiKey = (new ApiKey)->newFromBuilder($record['api_key']);
        $apiKey->setAncestorIpAllowlists(is_array($record['ancestor_ip_allowlists'] ?? null) ? $record['ancestor_ip_allowlists'] : []);
        $apiKey->setRelation('user', $user);

        if ($apiKey->isRevoked()) {
            return [
                'status' => 'revoked',
                'apiKey' => null,
                'user' => null,
                'message' => 'This API key has been revoked.',
            ];
        }

        if ($apiKey->isExpired()) {
            return [
                'status' => 'expired',
                'apiKey' => null,
                'user' => null,
                'message' => 'This API key has expired.',
            ];
        }

        if ($user->isSuspended()) {
            return [
                'status' => 'suspended',
                'apiKey' => null,
                'user' => null,
                'message' => 'The account associated with this API key is suspended.',
            ];
        }

        if ($expectedScope === ApiKey::TYPE_APPLICATION && ! $user->is_admin) {
            return [
                'status' => 'forbidden_admin',
                'apiKey' => null,
                'user' => null,
                'message' => 'Application API keys require an active administrator account.',
            ];
        }

        $clientIp = $request->ip();

        if (! $apiKey->allowsIp($clientIp)) {
            return [
                'status' => 'forbidden_ip',
                'apiKey' => null,
                'user' => null,
                'message' => 'Requests from this IP address are not permitted for this API key.',
            ];
        }

        $this->touchLastUsed($apiKey, $clientIp);

        return [
            'status' => 'ok',
            'apiKey' => $apiKey,
            'user' => $user,
            'message' => 'Authenticated.',
        ];
    }

    /**
     * Debounce last_used_at updates to minimize DB write contention under high throughput.
     */
    private function touchLastUsed(ApiKey $apiKey, ?string $ip): void
    {
        $debounceSeconds = max(5, (int) config('api.last_used_debounce_seconds', 60));
        $touchKey = "api_key:touch:v1:{$apiKey->id}";

        if (! Cache::add($touchKey, 1, $debounceSeconds)) {
            return;
        }

        $now = Carbon::now();
        $threshold = $now->copy()->subSeconds($debounceSeconds);

        DB::table('api_keys')
            ->where('id', $apiKey->id)
            ->where(function ($query) use ($threshold): void {
                $query->whereNull('last_used_at')
                    ->orWhere('last_used_at', '<', $threshold);
            })
            ->update([
                'last_used_at' => $now,
                'last_used_ip' => $ip !== null ? substr($ip, 0, 45) : null,
            ]);
    }

    /**
     * Load active ancestors, reject revoked/expired chains, and intersect inherited constraints.
     *
     * @return array{
     *     failure: ?array{
     *         status: 'revoked'|'expired',
     *         apiKey: null,
     *         user: null,
     *         message: string
     *     },
     *     record: ?array{
     *         api_key: array<string, mixed>,
     *         ancestor_ip_allowlists: list<list<string>>,
     *         user: array<string, mixed>
     *     }
     * }
     */
    private function resolveEffectiveRecord(ApiKey $model): array
    {
        $ancestors = [];
        $parentId = $model->parent_id;
        $visited = [$model->id => true];
        $depth = 0;

        while ($parentId !== null && $depth < self::MAX_ANCESTOR_DEPTH) {
            if (isset($visited[$parentId])) {
                return [
                    'failure' => [
                        'status' => 'revoked',
                        'apiKey' => null,
                        'user' => null,
                        'message' => 'This API key has been revoked.',
                    ],
                    'record' => null,
                ];
            }

            $visited[$parentId] = true;
            $parent = ApiKey::query()->find($parentId, [
                'id',
                'parent_id',
                'type',
                'permissions',
                'allowed_ips',
                'allowed_servers',
                'rate_limit',
                'expires_at',
                'revoked_at',
            ]);

            if (! $parent || $parent->type !== $model->type || $parent->isRevoked()) {
                return [
                    'failure' => [
                        'status' => 'revoked',
                        'apiKey' => null,
                        'user' => null,
                        'message' => 'This API key has been revoked.',
                    ],
                    'record' => null,
                ];
            }

            if ($parent->isExpired()) {
                return [
                    'failure' => [
                        'status' => 'expired',
                        'apiKey' => null,
                        'user' => null,
                        'message' => 'This API key has expired.',
                    ],
                    'record' => null,
                ];
            }

            $ancestors[] = $parent;
            $parentId = $parent->parent_id;
            $depth++;
        }

        if ($parentId !== null) {
            return [
                'failure' => [
                    'status' => 'revoked',
                    'apiKey' => null,
                    'user' => null,
                    'message' => 'This API key has been revoked.',
                ],
                'record' => null,
            ];
        }

        $apiKeyAttributes = Arr::except($model->getAttributes(), ['token_hash']);
        $ancestorIpAllowlists = [];

        if ($ancestors !== []) {
            foreach ($ancestors as $ancestor) {
                if ($ancestor->allowed_ips !== null) {
                    $ancestorIpAllowlists[] = array_values(array_filter($ancestor->allowed_ips, 'is_string'));
                }
            }

            // Intersect permissions unless the child and every ancestor hold ['*'].
            $allWildcard = in_array('*', $model->permissionList(), true)
                && collect($ancestors)->every(static fn (ApiKey $a): bool => in_array('*', $a->permissionList(), true));

            if (! $allWildcard) {
                $effectivePermissions = $this->permissionRegistry->expandGrantedPermissions(
                    $model->type,
                    $model->permissionList(),
                );

                foreach ($ancestors as $ancestor) {
                    if (in_array('*', $ancestor->permissionList(), true)) {
                        continue;
                    }

                    $ancestorPermissions = $this->permissionRegistry->expandGrantedPermissions(
                        $model->type,
                        $ancestor->permissionList(),
                    );
                    $effectivePermissions = array_values(array_intersect($effectivePermissions, $ancestorPermissions));
                }

                $apiKeyAttributes['permissions'] = json_encode($effectivePermissions);
            }

            // Intersect server scopes for Client API keys.
            if ($model->type === ApiKey::TYPE_CLIENT) {
                $effectiveServers = $model->allowed_servers !== null
                    ? array_values(array_map('intval', $model->allowed_servers))
                    : null;

                foreach ($ancestors as $ancestor) {
                    if ($ancestor->allowed_servers === null) {
                        continue;
                    }

                    $ancestorServers = array_values(array_map('intval', $ancestor->allowed_servers));
                    $effectiveServers = $effectiveServers === null
                        ? $ancestorServers
                        : array_values(array_intersect($effectiveServers, $ancestorServers));
                }

                $apiKeyAttributes['allowed_servers'] = $effectiveServers === null
                    ? null
                    : json_encode($effectiveServers);
            }

            // Intersect expiration timestamp with earliest ancestor deadline.
            $earliestExpiry = $model->expires_at;
            foreach ($ancestors as $ancestor) {
                if (
                    $ancestor->expires_at !== null
                    && ($earliestExpiry === null || $ancestor->expires_at->lessThan($earliestExpiry))
                ) {
                    $earliestExpiry = $ancestor->expires_at;
                }
            }

            if ($earliestExpiry !== null) {
                $apiKeyAttributes['expires_at'] = $model->fromDateTime($earliestExpiry);
            }

            // Intersect rate limit with tightest ancestor cap (respecting explicit & tier defaults).
            $effectiveRateLimit = $model->rate_limit;
            foreach ($ancestors as $ancestor) {
                $ancestorCap = $ancestor->effectiveRateLimit();

                if ($effectiveRateLimit !== null) {
                    $effectiveRateLimit = min($effectiveRateLimit, $ancestorCap);
                } elseif ($ancestor->rate_limit !== null) {
                    $effectiveRateLimit = $ancestorCap;
                }
            }

            if ($effectiveRateLimit !== null) {
                $apiKeyAttributes['rate_limit'] = max(1, $effectiveRateLimit);
            }
        }

        return [
            'failure' => null,
            'record' => [
                'api_key' => $apiKeyAttributes,
                'ancestor_ip_allowlists' => $ancestorIpAllowlists,
                'user' => $model->user->getAttributes(),
            ],
        ];
    }
}
