<?php

namespace App\Services\Api;

use App\Models\ApiKey;
use App\Models\User;
use Illuminate\Http\Request;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\DB;

class ApiKeyAuthenticationService
{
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

        /** @var array<string, mixed>|null $record */
        $record = Cache::remember(
            ApiKeyService::cacheKey($parsed['identifier']),
            $ttl,
            static function () use ($parsed): ?array {
                $model = ApiKey::query()
                    ->with('user:id,name,email,is_admin,suspended_at,email_verified_at,two_factor_confirmed_at')
                    ->where('identifier', $parsed['identifier'])
                    ->first();

                if (! $model || ! $model->user) {
                    return null;
                }

                return [
                    'api_key' => $model->getAttributes(),
                    'user' => $model->user->getAttributes(),
                ];
            },
        );

        if ($record === null) {
            return [
                'status' => 'invalid',
                'apiKey' => null,
                'user' => null,
                'message' => 'Invalid API credentials.',
            ];
        }

        $expectedHash = (string) ($record['api_key']['token_hash'] ?? '');
        $presentedHash = hash('sha256', $parsed['secret']);

        if ($expectedHash === '' || ! hash_equals($expectedHash, $presentedHash)) {
            return [
                'status' => 'invalid',
                'apiKey' => null,
                'user' => null,
                'message' => 'Invalid API credentials.',
            ];
        }

        $user = (new User)->newFromBuilder($record['user']);
        $apiKey = (new ApiKey)->newFromBuilder($record['api_key']);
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
}
