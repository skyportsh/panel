<?php

use App\Models\ApiKey;
use App\Models\User;
use App\Models\UserActivity;
use App\Services\Api\ApiKeyService;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\RateLimiter;
use Illuminate\Support\Str;

test('api health endpoint returns readiness metadata and security headers', function () {
    $response = $this->withHeaders([
        'X-Request-Id' => 'trace-health-123',
    ])->getJson('/api/v1/health');

    $response->assertOk()
        ->assertHeader('X-Request-Id', 'trace-health-123')
        ->assertHeader('X-Content-Type-Options', 'nosniff')
        ->assertHeader('X-Frame-Options', 'DENY')
        ->assertHeader('Referrer-Policy', 'no-referrer')
        ->assertJsonPath('object', 'health')
        ->assertJsonPath('attributes.status', 'ok')
        ->assertJsonPath('attributes.api_version', 'v1');
});

test('api rejects missing, malformed, wrong-secret, revoked, and expired bearer tokens', function () {
    $user = User::factory()->create(['is_admin' => true]);
    $service = app(ApiKeyService::class);

    $valid = $service->create($user, ApiKey::TYPE_CLIENT, [
        'name' => 'Valid',
        'permissions' => ['account.read'],
    ]);

    $revoked = $service->create($user, ApiKey::TYPE_CLIENT, [
        'name' => 'Revoked',
        'permissions' => ['account.read'],
    ]);
    $revoked['apiKey']->forceFill(['revoked_at' => now()])->save();

    $expired = $service->create($user, ApiKey::TYPE_CLIENT, [
        'name' => 'Expired',
        'permissions' => ['account.read'],
        'expires_at' => now()->subMinute(),
    ]);

    $wrongSecret = 'skp_c_'.$valid['apiKey']->identifier.'_'.str_repeat('a', 48);

    $this->getJson('/api/v1/client/account')
        ->assertUnauthorized()
        ->assertHeader('WWW-Authenticate', 'Bearer realm="Skyport API"')
        ->assertJsonPath('errors.0.code', 'AuthenticationException');

    $this->withToken('invalid-token-format')
        ->getJson('/api/v1/client/account')
        ->assertUnauthorized();

    $this->withToken($wrongSecret)
        ->getJson('/api/v1/client/account')
        ->assertUnauthorized();

    $this->withToken($revoked['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertUnauthorized();

    $this->withToken($expired['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertUnauthorized();

    $this->withToken($valid['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertOk()
        ->assertJsonPath('object', 'account')
        ->assertJsonPath('attributes.email', $user->email);
});

test('api enforces strict prefix separation between client and application tokens', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $service = app(ApiKeyService::class);

    $clientKey = $service->create($admin, ApiKey::TYPE_CLIENT, [
        'name' => 'Client Key',
        'permissions' => ['*'],
    ]);

    $appKey = $service->create($admin, ApiKey::TYPE_APPLICATION, [
        'name' => 'App Key',
        'permissions' => ['*'],
    ]);

    $this->withToken($clientKey['plainTextToken'])
        ->getJson('/api/v1/application/overview')
        ->assertForbidden()
        ->assertJsonPath('errors.0.code', 'AuthorizationException');

    $this->withToken($appKey['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertForbidden()
        ->assertJsonPath('errors.0.code', 'AuthorizationException');

    $this->withToken($appKey['plainTextToken'])
        ->getJson('/api/v1/application/overview')
        ->assertOk();
});

test('api key cache stores plain arrays safely and evicts immediately on user suspension, demotion, and deletion', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $targetAdmin = User::factory()->create(['is_admin' => true]);
    $service = app(ApiKeyService::class);

    $adminAppKey = $service->create($admin, ApiKey::TYPE_APPLICATION, [
        'name' => 'Root Admin Key',
        'permissions' => ['*'],
    ]);
    $appKey = $service->create($targetAdmin, ApiKey::TYPE_APPLICATION, [
        'name' => 'Target Admin App Key',
        'permissions' => ['*'],
    ]);
    $clientKey = $service->create($targetAdmin, ApiKey::TYPE_CLIENT, [
        'name' => 'Target Client Key',
        'permissions' => ['*'],
    ]);

    // Warm caches.
    $this->withToken($appKey['plainTextToken'])
        ->getJson('/api/v1/application/overview')
        ->assertOk();
    $this->withToken($clientKey['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertOk();

    $verifiedKey = ApiKeyService::verifiedCacheKey(
        $appKey['apiKey']->type,
        $appKey['apiKey']->identifier,
        $appKey['apiKey']->token_hash,
    );
    $cachedPayload = Cache::get($verifiedKey);
    expect($cachedPayload)->toBeArray()
        ->and($cachedPayload)->not->toHaveKey('token_hash')
        ->and($cachedPayload['api_key'] ?? [])->not->toHaveKey('token_hash')
        ->and(Cache::get('api_key:v1:'.$appKey['apiKey']->identifier))->toBeNull();

    // Demote admin via Application API: application token must fail immediately.
    $this->withToken($adminAppKey['plainTextToken'])
        ->patchJson("/api/v1/application/users/{$targetAdmin->id}", [
            'is_admin' => false,
        ])
        ->assertOk()
        ->assertJsonPath('attributes.is_admin', false);

    $this->withToken($appKey['plainTextToken'])
        ->getJson('/api/v1/application/overview')
        ->assertForbidden()
        ->assertJsonPath('errors.0.code', 'AuthorizationException');

    // Client key still works until suspended.
    $this->withToken($clientKey['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertOk();

    $this->actingAs($admin)
        ->post(route('admin.users.suspend', $targetAdmin), [
            'reason' => 'Security hold',
        ])
        ->assertRedirect();

    $this->withToken($clientKey['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertForbidden()
        ->assertJsonPath('errors.0.code', 'AuthorizationException');

    // Unsuspend restores client key access until user is deleted.
    $this->actingAs($admin)
        ->post(route('admin.users.unsuspend', $targetAdmin))
        ->assertRedirect();

    $this->withToken($clientKey['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertOk();

    $this->actingAs($admin)
        ->delete(route('admin.users.destroy', $targetAdmin))
        ->assertRedirect();

    expect(Cache::get(ApiKeyService::verifiedCacheKey(
        $clientKey['apiKey']->type,
        $clientKey['apiKey']->identifier,
        $clientKey['apiKey']->token_hash,
    )))->toBeNull();
    $this->withToken($clientKey['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertUnauthorized();
});

test('api key auth cache is flushed immediately on client api password rotation including descendant keys', function () {
    $user = User::factory()->create();
    $service = app(ApiKeyService::class);

    $parentKey = $service->create($user, ApiKey::TYPE_CLIENT, [
        'name' => 'Parent Account Key',
        'permissions' => ['account.*'],
    ]);

    $childKey = $service->create($user, ApiKey::TYPE_CLIENT, [
        'name' => 'Child Account Key',
        'parent_id' => $parentKey['apiKey']->id,
        'permissions' => ['account.read'],
    ]);

    $this->withToken($parentKey['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertOk();
    $this->withToken($childKey['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertOk();

    $parentCacheKey = ApiKeyService::verifiedCacheKey(
        $parentKey['apiKey']->type,
        $parentKey['apiKey']->identifier,
        $parentKey['apiKey']->token_hash,
    );
    $childCacheKey = ApiKeyService::verifiedCacheKey(
        $childKey['apiKey']->type,
        $childKey['apiKey']->identifier,
        $childKey['apiKey']->token_hash,
    );

    expect(Cache::get($parentCacheKey))->toBeArray()
        ->and(Cache::get($childCacheKey))->toBeArray();

    $this->withToken($parentKey['plainTextToken'])
        ->putJson('/api/v1/client/account/password', [
            'current_password' => 'password',
            'password' => 'RotatedStrongPass!42',
            'password_confirmation' => 'RotatedStrongPass!42',
        ])
        ->assertOk();

    expect(Cache::get($parentCacheKey))->toBeNull()
        ->and(Cache::get($childCacheKey))->toBeNull();
});

test('api rejects token prefix swap forgery between client and application keys', function () {
    $admin = User::factory()->create(['is_admin' => true]);
    $service = app(ApiKeyService::class);

    $clientKey = $service->create($admin, ApiKey::TYPE_CLIENT, [
        'name' => 'Admin Client Key',
        'permissions' => ['*'],
    ]);

    $appKey = $service->create($admin, ApiKey::TYPE_APPLICATION, [
        'name' => 'Admin App Key',
        'permissions' => ['*'],
    ]);

    $forgedAppToken = str_replace(ApiKey::PREFIX_CLIENT, ApiKey::PREFIX_APPLICATION, $clientKey['plainTextToken']);
    $forgedClientToken = str_replace(ApiKey::PREFIX_APPLICATION, ApiKey::PREFIX_CLIENT, $appKey['plainTextToken']);

    $this->withToken($forgedAppToken)
        ->getJson('/api/v1/application/overview')
        ->assertUnauthorized();

    $this->withToken($forgedClientToken)
        ->getJson('/api/v1/client/account')
        ->assertUnauthorized();
});

test('api rejects spoofed X-Forwarded-For headers unless proxy is explicitly trusted', function () {
    $user = User::factory()->create();
    $created = app(ApiKeyService::class)->create($user, ApiKey::TYPE_CLIENT, [
        'name' => 'Trusted Proxy Check Key',
        'permissions' => ['account.read'],
        'allowed_ips' => ['203.0.113.0/24'],
    ]);

    $this->withServerVariables(['REMOTE_ADDR' => '198.51.100.12'])
        ->withHeaders(['X-Forwarded-For' => '203.0.113.9'])
        ->withToken($created['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertForbidden()
        ->assertJsonPath('errors.0.code', 'AuthorizationException');

    // Empty allowed_ips must fail closed, and API validation rejects empty lists.
    $emptyListKey = app(ApiKeyService::class)->create($user, ApiKey::TYPE_CLIENT, [
        'name' => 'Fail-Closed Empty IPs',
        'permissions' => ['*'],
        'allowed_ips' => [],
    ]);

    $this->withToken($emptyListKey['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertForbidden();

    $openKey = app(ApiKeyService::class)->create($user, ApiKey::TYPE_CLIENT, [
        'name' => 'Open Key',
        'permissions' => ['account.api_keys.*'],
    ]);

    $this->withToken($openKey['plainTextToken'])
        ->postJson('/api/v1/client/account/api-keys', [
            'name' => 'Empty IP Validation',
            'permissions' => ['account.read'],
            'allowed_ips' => [],
        ])
        ->assertUnprocessable()
        ->assertJsonPath('errors.0.source.field', 'allowed_ips');
});

test('api throttles repeated pre-auth failures by identifier and ip before lookup', function () {
    $user = User::factory()->create();
    $key = app(ApiKeyService::class)->create($user, ApiKey::TYPE_CLIENT, [
        'name' => 'Brute Force Target',
        'permissions' => ['account.read'],
    ]);

    $badToken = ApiKey::PREFIX_CLIENT.$key['apiKey']->identifier.'_'.str_repeat('Z', ApiKey::SECRET_LENGTH);
    $ip = '198.51.100.77';

    RateLimiter::clear("api:auth_fail:ip:{$ip}");
    RateLimiter::clear("api:auth_fail:id:{$key['apiKey']->identifier}");

    $maxIdFailures = (int) config('api.rate_limits.auth_failures_per_identifier', 15);

    for ($i = 0; $i < $maxIdFailures; $i++) {
        $this->withServerVariables(['REMOTE_ADDR' => $ip])
            ->withToken($badToken)
            ->getJson('/api/v1/client/account')
            ->assertUnauthorized();
    }

    $this->withServerVariables(['REMOTE_ADDR' => $ip])
        ->withToken($badToken)
        ->getJson('/api/v1/client/account')
        ->assertTooManyRequests()
        ->assertHeader('Retry-After')
        ->assertJsonPath('errors.0.code', 'TooManyRequestsHttpException');
});

test('api enforces cidr ip allowlists and debounces last_used_at updates', function () {
    $user = User::factory()->create();
    $created = app(ApiKeyService::class)->create($user, ApiKey::TYPE_CLIENT, [
        'name' => 'CIDR Key',
        'permissions' => ['account.read'],
        'allowed_ips' => ['203.0.113.0/24'],
    ]);

    $this->withServerVariables(['REMOTE_ADDR' => '198.51.100.12'])
        ->withToken($created['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertForbidden()
        ->assertJsonPath('errors.0.code', 'AuthorizationException');

    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.44'])
        ->withToken($created['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertOk();

    $created['apiKey']->refresh();
    $firstLastUsed = $created['apiKey']->last_used_at;

    expect($firstLastUsed)->not->toBeNull()
        ->and($created['apiKey']->last_used_ip)->toBe('203.0.113.44');

    // Within 60s debounce window, another IP inside the same CIDR does not trigger a DB write.
    $this->travel(10)->seconds();
    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.99'])
        ->withToken($created['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertOk();

    $created['apiKey']->refresh();
    expect($created['apiKey']->last_used_at->equalTo($firstLastUsed))->toBeTrue();

    // After debounce window elapses, timestamp and IP update.
    $this->travel(65)->seconds();
    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.99'])
        ->withToken($created['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertOk();

    $created['apiKey']->refresh();
    expect($created['apiKey']->last_used_ip)->toBe('203.0.113.99')
        ->and($created['apiKey']->last_used_at->greaterThan($firstLastUsed))->toBeTrue();
});

test('api applies custom per-key rate limits and exposes rate limit headers', function () {
    $user = User::factory()->create();
    $created = app(ApiKeyService::class)->create($user, ApiKey::TYPE_CLIENT, [
        'name' => 'Tight Limit Key',
        'permissions' => ['account.read'],
        'rate_limit' => 2,
    ]);

    RateLimiter::clear('api-v1:key:'.$created['apiKey']->id);

    $this->withToken($created['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertOk()
        ->assertHeader('X-RateLimit-Limit', '2')
        ->assertHeader('X-RateLimit-Remaining', '1');

    $this->withToken($created['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertOk()
        ->assertHeader('X-RateLimit-Remaining', '0');

    $this->withToken($created['plainTextToken'])
        ->getJson('/api/v1/client/account')
        ->assertTooManyRequests()
        ->assertHeader('Retry-After')
        ->assertJsonPath('errors.0.code', 'TooManyRequestsHttpException');
});

test('api activity audit log records key metadata and redacts session and sensitive query parameters', function () {
    $user = User::factory()->create();
    $created = app(ApiKeyService::class)->create($user, ApiKey::TYPE_CLIENT, [
        'name' => 'Audit Key',
        'permissions' => ['account.*'],
    ]);

    config(['session.driver' => 'database']);
    $sessionId = Str::random(40);
    DB::table('sessions')->insert([
        'id' => $sessionId,
        'user_id' => $user->id,
        'ip_address' => '127.0.0.1',
        'user_agent' => 'Test',
        'payload' => 'payload',
        'last_activity' => now()->timestamp,
    ]);

    $this->withToken($created['plainTextToken'])
        ->deleteJson("/api/v1/client/account/sessions/{$sessionId}?token=super-secret-query-value&page=1")
        ->assertNoContent();

    $activity = UserActivity::query()->latest('id')->first();
    expect($activity)->not->toBeNull()
        ->and($activity->path)->not->toContain($sessionId)
        ->and($activity->context['api_key_id'] ?? null)->toBe($created['apiKey']->id)
        ->and($activity->context['api_key_identifier'] ?? null)->toBe($created['apiKey']->identifier)
        ->and($activity->context['api_key_type'] ?? null)->toBe(ApiKey::TYPE_CLIENT)
        ->and($activity->context['query'])->not->toHaveKey('token')
        ->and((string) ($activity->context['query']['page'] ?? ''))->toBe('1');
});
