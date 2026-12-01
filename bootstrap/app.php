<?php

use App\Http\Middleware\ApplyAppSettings;
use App\Http\Middleware\AuthenticateApiKey;
use App\Http\Middleware\EnsureUserIsNotSuspended;
use App\Http\Middleware\HandleAppearance;
use App\Http\Middleware\HandleInertiaRequests;
use App\Http\Middleware\RecordUserActivity;
use App\Http\Middleware\RequireApiPermission;
use App\Http\Middleware\SecureHeaders;
use App\Models\Server;
use App\Services\AppSettingsService;
use Illuminate\Auth\Access\AuthorizationException;
use Illuminate\Auth\AuthenticationException;
use Illuminate\Database\Eloquent\ModelNotFoundException;
use Illuminate\Foundation\Application;
use Illuminate\Foundation\Configuration\Exceptions;
use Illuminate\Foundation\Configuration\Middleware;
use Illuminate\Http\Exceptions\ThrottleRequestsException;
use Illuminate\Http\Middleware\AddLinkHeadersForPreloadedAssets;
use Illuminate\Http\Request;
use Illuminate\Routing\Middleware\ThrottleRequests;
use Illuminate\Support\Facades\View;
use Illuminate\Support\Str;
use Illuminate\Validation\ValidationException;
use Inertia\Inertia;
use Symfony\Component\HttpFoundation\Response;
use Symfony\Component\HttpKernel\Exception\AccessDeniedHttpException;
use Symfony\Component\HttpKernel\Exception\HttpExceptionInterface;
use Symfony\Component\HttpKernel\Exception\MethodNotAllowedHttpException;
use Symfony\Component\HttpKernel\Exception\NotFoundHttpException;

return Application::configure(basePath: dirname(__DIR__))
    ->withRouting(
        web: __DIR__.'/../routes/web.php',
        api: __DIR__.'/../routes/api.php',
        commands: __DIR__.'/../routes/console.php',
        health: '/up',
    )
    ->withMiddleware(function (Middleware $middleware): void {
        $middleware->trustProxies(at: []);
        $middleware->encryptCookies(except: ['appearance', 'sidebar_state']);
        $middleware->trimStrings(except: ['contents']);

        $middleware->alias([
            'api.auth' => AuthenticateApiKey::class,
            'api.permission' => RequireApiPermission::class,
        ]);

        $middleware->prependToPriorityList(ThrottleRequests::class, AuthenticateApiKey::class);

        $middleware->web(
            append: [
                ApplyAppSettings::class,
                HandleAppearance::class,
                EnsureUserIsNotSuspended::class,
                RecordUserActivity::class,
                SecureHeaders::class,
                HandleInertiaRequests::class,
                AddLinkHeadersForPreloadedAssets::class,
            ],
        );
    })
    ->withExceptions(function (Exceptions $exceptions): void {
        $exceptions->render(function (Throwable $exception, Request $request): ?Response {
            if (! $request->is('api/v1/*')) {
                return null;
            }

            $requestId = $request->attributes->get('api_request_id');
            if (! is_string($requestId) || $requestId === '') {
                $requestId = (string) Str::uuid();
            }

            $headers = [
                'X-Request-Id' => $requestId,
                'X-Content-Type-Options' => 'nosniff',
                'Cache-Control' => 'no-store, private',
            ];

            if ($exception instanceof ValidationException) {
                $errors = [];

                foreach ($exception->errors() as $field => $messages) {
                    foreach ((array) $messages as $detail) {
                        $errors[] = [
                            'code' => 'ValidationException',
                            'status' => '422',
                            'detail' => (string) $detail,
                            'source' => ['field' => (string) $field],
                        ];
                    }
                }

                return response()->json([
                    'message' => $exception->getMessage(),
                    'errors' => $errors,
                ], 422, $headers);
            }

            if ($exception instanceof AuthenticationException) {
                return response()->json([
                    'message' => $exception->getMessage() ?: 'Unauthenticated.',
                    'errors' => [
                        [
                            'code' => 'AuthenticationException',
                            'status' => '401',
                            'detail' => $exception->getMessage() ?: 'Unauthenticated.',
                        ],
                    ],
                ], 401, $headers + ['WWW-Authenticate' => 'Bearer realm="Skyport API"']);
            }

            if ($exception instanceof AuthorizationException || $exception instanceof AccessDeniedHttpException) {
                $detail = $exception->getMessage() ?: 'You are not authorized to perform this action.';

                return response()->json([
                    'message' => $detail,
                    'errors' => [
                        [
                            'code' => 'AuthorizationException',
                            'status' => '403',
                            'detail' => $detail,
                        ],
                    ],
                ], 403, $headers);
            }

            if ($exception instanceof NotFoundHttpException || $exception instanceof ModelNotFoundException) {
                $detail = $exception->getPrevious() instanceof ModelNotFoundException
                    ? 'The requested resource could not be found.'
                    : ($exception->getMessage() ?: 'The requested resource could not be found.');

                return response()->json([
                    'message' => $detail,
                    'errors' => [
                        [
                            'code' => 'NotFoundHttpException',
                            'status' => '404',
                            'detail' => $detail,
                        ],
                    ],
                ], 404, $headers);
            }

            if ($exception instanceof MethodNotAllowedHttpException) {
                return response()->json([
                    'message' => 'HTTP method not allowed for this endpoint.',
                    'errors' => [
                        [
                            'code' => 'MethodNotAllowedHttpException',
                            'status' => '405',
                            'detail' => 'HTTP method not allowed for this endpoint.',
                        ],
                    ],
                ], 405, $headers + $exception->getHeaders());
            }

            if ($exception instanceof ThrottleRequestsException) {
                return response()->json([
                    'message' => 'Too many API requests. Please slow down and respect Retry-After.',
                    'errors' => [
                        [
                            'code' => 'TooManyRequestsHttpException',
                            'status' => '429',
                            'detail' => 'Rate limit exceeded for this API key.',
                        ],
                    ],
                ], 429, $headers + $exception->getHeaders());
            }

            if ($exception instanceof HttpExceptionInterface) {
                $status = $exception->getStatusCode();
                $detail = $exception->getMessage() ?: 'Request failed.';
                $code = match ($status) {
                    401 => 'AuthenticationException',
                    403 => 'AuthorizationException',
                    404 => 'NotFoundHttpException',
                    default => class_basename($exception),
                };

                return response()->json([
                    'message' => $detail,
                    'errors' => [
                        [
                            'code' => $code,
                            'status' => (string) $status,
                            'detail' => $detail,
                        ],
                    ],
                ], $status, $headers + $exception->getHeaders());
            }

            $detail = config('app.debug') && ! app()->isProduction()
                ? $exception->getMessage()
                : 'An unexpected internal server error occurred.';

            return response()->json([
                'message' => $detail,
                'errors' => [
                    [
                        'code' => 'InternalServerError',
                        'status' => '500',
                        'detail' => $detail,
                    ],
                ],
            ], 500, $headers);
        });

        $exceptions->render(function (NotFoundHttpException $exception, Request $request): ?Response {
            $previous = $exception->getPrevious();

            if (! $previous instanceof ModelNotFoundException || $previous->getModel() !== Server::class) {
                return null;
            }

            if ($request->expectsJson() || $request->is('api/*')) {
                return null;
            }

            if ($request->hasSession()) {
                $missingIds = array_filter(
                    array_map('intval', (array) $previous->getIds()),
                    static fn (int $id): bool => $id > 0,
                );
                $recentIds = $request->session()->get('recent_server_ids', []);

                if (is_array($recentIds) && $missingIds !== []) {
                    $request->session()->put(
                        'recent_server_ids',
                        array_values(array_diff($recentIds, $missingIds)),
                    );
                }
            }

            $statusCode = in_array($request->method(), ['PUT', 'PATCH', 'DELETE'], true) ? 303 : 302;

            if ($request->is('admin/servers/*') && $request->user()?->is_admin) {
                return redirect()
                    ->route('admin.servers.index', status: $statusCode)
                    ->with('warning', 'Server not found or has been deleted.');
            }

            if ($request->is('server/*')) {
                return redirect()
                    ->route('home', status: $statusCode)
                    ->with('warning', 'Server not found or has been deleted.');
            }

            return null;
        });

        $exceptions->respond(function (Response $response, Throwable $exception, Request $request): Response {
            if ($request->expectsJson() || $request->is('api/*')) {
                return $response;
            }

            $status = $response->getStatusCode();
            $shouldRenderClientError = in_array($status, [403, 404, 405], true);
            $shouldRenderServerError = in_array($status, [500, 503], true)
                && ! config('app.debug')
                && ! app()->environment(['local', 'testing']);

            if ($shouldRenderClientError || $shouldRenderServerError) {
                View::share('appearance', $request->cookie('appearance') ?? 'system');

                $appName = (string) config('app.name', 'Skyport');
                $themeCSS = null;

                try {
                    $settings = app(AppSettingsService::class);
                    $appName = $settings->appName();
                    $themeCSS = $settings->buildThemeCSS();
                } catch (Throwable) {
                }

                $inertiaResponse = Inertia::render('errors/error', [
                    'status' => $status,
                    'name' => $appName,
                    'appName' => $appName,
                    'themeCSS' => $themeCSS,
                    'path' => $request->getPathInfo(),
                    'method' => $request->method(),
                ])
                    ->toResponse($request)
                    ->setStatusCode($status);

                if ($status === 405 && $response->headers->has('Allow')) {
                    $inertiaResponse->headers->set('Allow', (string) $response->headers->get('Allow'));
                }

                return $inertiaResponse;
            }

            return $response;
        });
    })
    ->create();
