<?php

namespace App\Http\Controllers;

use App\Models\ApiKey;
use App\Services\Api\ApiPermissionRegistry;
use App\Services\Api\OpenApiSpecificationService;
use App\Services\AppSettingsService;
use App\Services\PanelVersionService;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\View;
use Inertia\Inertia;
use Symfony\Component\HttpFoundation\Response;

class ApiDocsController extends Controller
{
    public function __construct(
        private OpenApiSpecificationService $openApiService,
        private ApiPermissionRegistry $permissionRegistry,
        private PanelVersionService $panelVersionService,
        private AppSettingsService $appSettingsService,
    ) {}

    public function show(Request $request): Response
    {
        abort_unless((bool) config('api.public_docs_enabled', true), Response::HTTP_NOT_FOUND);

        View::share('appearance', $request->cookie('appearance') ?? 'system');

        $exposeVersion = (bool) config('api.expose_version', false);

        $response = Inertia::render('docs/api', [
            'appName' => $this->appSettingsService->appName(),
            'baseUrl' => rtrim((string) config('app.url', 'http://localhost'), '/'),
            'openApiUrl' => route('api.v1.openapi', absolute: false),
            'version' => $exposeVersion ? $this->panelVersionService->current() : config('api.version', 'v1'),
            'protocolVersion' => $exposeVersion ? $this->panelVersionService->protocol() : config('api.version', 'v1'),
            'rateLimits' => config('api.rate_limits'),
            'paginationConfig' => config('api.pagination'),
            'endpoints' => $this->openApiService->catalogForUi(),
            'permissionGroups' => [
                'client' => $this->permissionRegistry->clientPermissionGroups(),
                'application' => $this->permissionRegistry->applicationPermissionGroups(),
            ],
            'prefixes' => [
                'client' => ApiKey::PREFIX_CLIENT,
                'application' => ApiKey::PREFIX_APPLICATION,
            ],
        ])->toResponse($request);

        $response->headers->set('X-Robots-Tag', 'noindex, nofollow');
        $response->headers->set('X-Content-Type-Options', 'nosniff');
        $response->headers->set('X-Frame-Options', 'DENY');
        $response->headers->set('Referrer-Policy', 'no-referrer');

        return $response;
    }

    public function schema(Request $request): Response
    {
        abort_unless((bool) config('api.public_docs_enabled', true), Response::HTTP_NOT_FOUND);

        $exposeVersion = (bool) config('api.expose_version', false);
        $cacheKey = 'api:openapi:v1:compiled:'.($exposeVersion ? 'full' : 'redacted');
        $ttl = max(1, (int) config('api.docs_cache_ttl_seconds', 300));

        /** @var array{json: string, etag: string} $cached */
        $cached = Cache::remember($cacheKey, now()->addSeconds($ttl), function (): array {
            $spec = $this->openApiService->build();
            $json = json_encode($spec, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE) ?: '{}';

            return [
                'json' => $json,
                'etag' => '"'.sha1($json).'"',
            ];
        });

        $headers = [
            'ETag' => $cached['etag'],
            'Cache-Control' => "public, max-age={$ttl}",
            'Vary' => 'Accept-Encoding',
            'X-Robots-Tag' => 'noindex, nofollow',
        ];

        if ($request->headers->get('If-None-Match') === $cached['etag']) {
            return response('', Response::HTTP_NOT_MODIFIED, $headers);
        }

        return response($cached['json'], Response::HTTP_OK, array_merge($headers, [
            'Content-Type' => 'application/json',
        ]));
    }

    public function health(): JsonResponse
    {
        $exposeVersion = (bool) config('api.expose_version', false);
        $attributes = [
            'status' => 'ok',
            'api_version' => config('api.version', 'v1'),
        ];

        if ($exposeVersion) {
            $attributes['panel_version'] = $this->panelVersionService->current();
            $attributes['protocol_version'] = $this->panelVersionService->protocol();
        }

        return response()->json([
            'object' => 'health',
            'attributes' => $attributes,
        ]);
    }
}
