<?php

use App\Models\User;
use App\Services\Api\OpenApiSpecificationService;
use App\Services\PanelVersionService;
use Illuminate\Routing\Route as LaravelRoute;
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
        ->assertInertia(fn ($page) => $page->component('docs/api'));
});
