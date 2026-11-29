<?php

namespace App\Http\Controllers;

use App\Models\ApiKey;
use App\Services\Api\ApiPermissionRegistry;
use App\Services\Api\OpenApiSpecificationService;
use App\Services\AppSettingsService;
use App\Services\PanelVersionService;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\View;
use Inertia\Inertia;
use Inertia\Response;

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
        View::share('appearance', $request->cookie('appearance') ?? 'system');

        return Inertia::render('docs/api', [
            'appName' => $this->appSettingsService->appName(),
            'baseUrl' => rtrim((string) config('app.url', 'http://localhost'), '/'),
            'openApiUrl' => route('api.v1.openapi', absolute: false),
            'version' => $this->panelVersionService->current(),
            'protocolVersion' => $this->panelVersionService->protocol(),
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
        ]);
    }

    public function schema(Request $request): JsonResponse
    {
        $spec = $this->openApiService->build();
        $json = json_encode($spec, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE) ?: '{}';
        $etag = '"'.sha1($json).'"';

        if ($request->headers->get('If-None-Match') === $etag) {
            return response()->json(null, 304, [
                'ETag' => $etag,
                'Cache-Control' => 'public, max-age=300',
            ]);
        }

        return response()->json($spec, 200, [
            'ETag' => $etag,
            'Cache-Control' => 'public, max-age=300',
        ], JSON_UNESCAPED_SLASHES);
    }

    public function health(): JsonResponse
    {
        return response()->json([
            'object' => 'health',
            'attributes' => [
                'status' => 'ok',
                'api_version' => config('api.version', 'v1'),
                'panel_version' => $this->panelVersionService->current(),
                'protocol_version' => $this->panelVersionService->protocol(),
            ],
        ]);
    }
}
