<?php

use App\Models\Allocation;
use App\Models\ApiKey;
use App\Models\Cargo;
use App\Models\Location;
use App\Models\Node;
use App\Models\Server;
use App\Models\User;
use App\Services\Api\ApiKeyService;
use App\Services\Api\OpenApiSpecificationService;
use App\Services\PanelVersionService;
use Illuminate\Routing\Route as LaravelRoute;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\RateLimiter;
use Illuminate\Support\Facades\Route;

test('openapi 3.1 schema validates structure, security schemes, and conditional etag caching', function () {
    $response = $this->getJson('/api/v1/openapi.json');

    $response->assertOk()
        ->assertHeader('ETag')
        ->assertJsonPath('openapi', '3.1.0')
        ->assertJsonPath('info.version', app(PanelVersionService::class)->current())
        ->assertJsonPath('components.securitySchemes.ClientApiKey.type', 'http')
        ->assertJsonPath('components.securitySchemes.ClientApiKey.scheme', 'bearer')
        ->assertJsonPath('components.securitySchemes.ApplicationApiKey.type', 'http')
        ->assertJsonPath('components.securitySchemes.ApplicationApiKey.scheme', 'bearer');

    $etag = $response->headers->get('ETag');

    $this->withHeaders(['If-None-Match' => $etag])
        ->getJson('/api/v1/openapi.json')
        ->assertStatus(304)
        ->assertHeader('ETag', $etag);
});

test('openapi specification matches every registered api/v1 route method and path 1:1', function () {
    $spec = app(OpenApiSpecificationService::class)->build();
    $documentedOps = [];

    foreach ($spec['paths'] as $path => $operations) {
        foreach ($operations as $method => $operation) {
            $documentedOps[] = strtoupper($method).' '.$path;
        }
    }

    $registeredOps = [];
    foreach (Route::getRoutes()->getRoutes() as $route) {
        /** @var LaravelRoute $route */
        $uri = '/'.ltrim($route->uri(), '/');
        if (! str_starts_with($uri, '/api/v1/')) {
            continue;
        }

        foreach ($route->methods() as $method) {
            if ($method === 'HEAD') {
                continue;
            }

            $registeredOps[] = strtoupper($method).' '.$uri;
        }
    }

    sort($documentedOps);
    sort($registeredOps);

    expect($documentedOps)->toBe($registeredOps);
});

test('interactive api docs page renders cleanly for guests and authenticated panel users', function () {
    $this->get('/docs/api')
        ->assertOk()
        ->assertInertia(fn ($page) => $page
            ->component('docs/api')
            ->where('openApiUrl', '/api/v1/openapi.json')
            ->has('endpoints')
            ->has('permissionGroups.client')
            ->has('permissionGroups.application'));

    $user = User::factory()->create();

    $this->actingAs($user)
        ->get('/docs/api')
        ->assertOk()
        ->assertHeader('X-Robots-Tag', 'noindex, nofollow')
        ->assertInertia(fn ($page) => $page->component('docs/api'));
});

test('openapi schema documents schemas accurately and redacts secrets and versions when disabled', function () {
    $spec = app(OpenApiSpecificationService::class)->build();
    $json = json_encode($spec) ?: '';

    // 1. system.openapi points to OpenApiDocument and public routes declare 429 responses.
    expect($spec['paths']['/api/v1/openapi.json']['get']['responses']['200']['content']['application/json']['schema']['$ref'] ?? null)
        ->toBe('#/components/schemas/OpenApiDocument')
        ->and($spec['paths']['/api/v1/health']['get']['responses'])->toHaveKey('429')
        ->and($spec['paths']['/api/v1/openapi.json']['get']['responses'])->toHaveKey('429');

    // 2. Non-paginated list endpoints reference ListResponse.
    expect($spec['paths']['/api/v1/client/servers/{server}/networking/allocations']['get']['responses']['200']['content']['application/json']['schema']['$ref'] ?? null)
        ->toBe('#/components/schemas/ListResponse')
        ->and($spec['paths']['/api/v1/client/account/sessions']['get']['responses']['200']['content']['application/json']['schema']['$ref'] ?? null)
        ->toBe('#/components/schemas/ListResponse');

    // 3. Write endpoints include typed schema properties and never embed dummy passwords.
    expect($spec['paths']['/api/v1/application/users']['post']['requestBody']['content']['application/json']['schema']['properties'] ?? [])
        ->toHaveKeys(['name', 'email', 'password', 'is_admin'])
        ->and($json)->not->toContain('CurrentPassword123!')
        ->and($json)->not->toContain('OldPassword123!')
        ->and($json)->not->toContain('NewStrongPass123!')
        ->and($json)->not->toContain('SecretPassword123');

    // 4. Version exposure and public docs toggles work safely.
    Cache::flush();
    config()->set('api.expose_version', false);

    $this->getJson('/api/v1/health')
        ->assertOk()
        ->assertJsonMissingPath('attributes.panel_version')
        ->assertJsonMissingPath('attributes.protocol_version');

    $this->getJson('/api/v1/openapi.json')
        ->assertOk()
        ->assertHeader('X-Robots-Tag', 'noindex, nofollow')
        ->assertJsonPath('info.version', 'v1')
        ->assertJsonMissingPath('info.x-protocol-version');

    config()->set('api.public_docs_enabled', false);
    $this->get('/docs/api')->assertNotFound();
    $this->getJson('/api/v1/openapi.json')->assertNotFound();

    // 5. Public /docs/api enforces throttle:api-docs.
    config()->set('api.public_docs_enabled', true);
    config()->set('api.rate_limits.docs', 2);
    $ip = '198.51.100.88';
    RateLimiter::clear("api-docs:{$ip}");

    $this->withServerVariables(['REMOTE_ADDR' => $ip])->get('/docs/api')->assertOk();
    $this->withServerVariables(['REMOTE_ADDR' => $ip])->get('/docs/api')->assertOk();
    $this->withServerVariables(['REMOTE_ADDR' => $ip])->get('/docs/api')->assertTooManyRequests();

    // 6. Typed resource schemas exist and link accurately to actual response shapes.
    expect($spec['components']['schemas'])->toHaveKeys(['HealthResponse', 'UserResponse', 'ApiKeyResponse', 'ClientServerResponse', 'ServerResponse'])
        ->and($spec['paths']['/api/v1/health']['get']['responses']['200']['content']['application/json']['schema']['$ref'] ?? null)
        ->toBe('#/components/schemas/HealthResponse')
        ->and($spec['paths']['/api/v1/client/servers/{server}']['get']['responses']['200']['content']['application/json']['schema']['$ref'] ?? null)
        ->toBe('#/components/schemas/ClientServerResponse')
        ->and($spec['paths']['/api/v1/application/servers/{server}']['get']['responses']['200']['content']['application/json']['schema']['$ref'] ?? null)
        ->toBe('#/components/schemas/ServerResponse')
        ->and($spec['paths']['/api/v1/application/users']['post']['responses']['201']['content']['application/json']['schema']['$ref'] ?? null)
        ->toBe('#/components/schemas/UserResponse');

    // Validate live client.servers.show & application.servers.show payloads match their declared OpenAPI attribute keys.
    $admin = User::factory()->create(['is_admin' => true]);
    $location = Location::factory()->create();
    $node = Node::factory()->create(['location_id' => $location->id]);
    $cargo = Cargo::factory()->create();
    $allocation = Allocation::factory()->create(['node_id' => $node->id]);
    $server = Server::factory()->create([
        'user_id' => $admin->id,
        'node_id' => $node->id,
        'cargo_id' => $cargo->id,
        'allocation_id' => $allocation->id,
    ]);

    $clientKey = app(ApiKeyService::class)->create($admin, ApiKey::TYPE_CLIENT, ['name' => 'Schema Client Key', 'permissions' => ['server.read']]);
    $appKey = app(ApiKeyService::class)->create($admin, ApiKey::TYPE_APPLICATION, ['name' => 'Schema App Key', 'permissions' => ['admin.servers.read']]);

    $clientPayload = $this->withToken($clientKey['plainTextToken'])
        ->getJson("/api/v1/client/servers/{$server->id}")
        ->assertOk()
        ->json('attributes');

    $clientRequiredKeys = $spec['components']['schemas']['ClientServerResponse']['properties']['attributes']['required'];
    foreach ($clientRequiredKeys as $key) {
        expect($clientPayload)->toHaveKey($key);
    }
    expect($clientPayload['limits'])->toHaveKeys(
        $spec['components']['schemas']['ClientServerResponse']['properties']['attributes']['properties']['limits']['required'],
    )->and($clientPayload['feature_limits'])->toHaveKeys(
        $spec['components']['schemas']['ClientServerResponse']['properties']['attributes']['properties']['feature_limits']['required'],
    );

    $appPayload = $this->withToken($appKey['plainTextToken'])
        ->getJson("/api/v1/application/servers/{$server->id}")
        ->assertOk()
        ->json('attributes');

    $appRequiredKeys = $spec['components']['schemas']['ServerResponse']['properties']['attributes']['required'];
    foreach ($appRequiredKeys as $key) {
        expect($appPayload)->toHaveKey($key);
    }
});

test('config/api.php honors documented environment variables directly', function () {
    $keys = [
        'API_PUBLIC_DOCS_ENABLED',
        'API_EXPOSE_VERSION',
        'TRUSTED_PROXIES',
        'SKYPORT_API_AUTH_FAIL_IP_LIMIT',
        'SKYPORT_API_AUTH_FAIL_ID_LIMIT',
        'SKYPORT_API_UNAUTH_RATE_LIMIT',
    ];

    $previousEnv = [];
    foreach ($keys as $key) {
        $previousEnv[$key] = [
            'getenv' => getenv($key),
            'env' => $_ENV[$key] ?? null,
            'server' => $_SERVER[$key] ?? null,
            'has_env' => array_key_exists($key, $_ENV),
            'has_server' => array_key_exists($key, $_SERVER),
        ];
    }

    try {
        $overrides = [
            'API_PUBLIC_DOCS_ENABLED' => 'false',
            'API_EXPOSE_VERSION' => 'false',
            'TRUSTED_PROXIES' => '127.0.0.1,10.0.0.0/8',
            'SKYPORT_API_AUTH_FAIL_IP_LIMIT' => '7',
            'SKYPORT_API_AUTH_FAIL_ID_LIMIT' => '3',
            'SKYPORT_API_UNAUTH_RATE_LIMIT' => '9',
        ];

        foreach ($overrides as $k => $v) {
            putenv("{$k}={$v}");
            $_ENV[$k] = $v;
            $_SERVER[$k] = $v;
        }

        $loaded = require config_path('api.php');

        expect($loaded['public_docs_enabled'])->toBeFalse()
            ->and($loaded['expose_version'])->toBeFalse()
            ->and($loaded['trusted_proxies'])->toBe(['127.0.0.1', '10.0.0.0/8'])
            ->and($loaded['rate_limits']['auth_failures_per_ip'])->toBe(7)
            ->and($loaded['rate_limits']['auth_failures_per_identifier'])->toBe(3)
            ->and($loaded['rate_limits']['unauthenticated'])->toBe(9);
    } finally {
        foreach ($keys as $key) {
            $prev = $previousEnv[$key];
            if ($prev['getenv'] === false) {
                putenv($key);
            } else {
                putenv("{$key}={$prev['getenv']}");
            }

            if ($prev['has_env']) {
                $_ENV[$key] = $prev['env'];
            } else {
                unset($_ENV[$key]);
            }

            if ($prev['has_server']) {
                $_SERVER[$key] = $prev['server'];
            } else {
                unset($_SERVER[$key]);
            }
        }
    }
});
