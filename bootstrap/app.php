<?php

use App\Http\Middleware\ApplyAppSettings;
use App\Http\Middleware\EnsureUserIsNotSuspended;
use App\Http\Middleware\HandleAppearance;
use App\Http\Middleware\HandleInertiaRequests;
use App\Http\Middleware\RecordUserActivity;
use App\Http\Middleware\SecureHeaders;
use App\Models\Server;
use App\Services\AppSettingsService;
use Illuminate\Database\Eloquent\ModelNotFoundException;
use Illuminate\Foundation\Application;
use Illuminate\Foundation\Configuration\Exceptions;
use Illuminate\Foundation\Configuration\Middleware;
use Illuminate\Http\Middleware\AddLinkHeadersForPreloadedAssets;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\View;
use Inertia\Inertia;
use Symfony\Component\HttpFoundation\Response;
use Symfony\Component\HttpKernel\Exception\NotFoundHttpException;

return Application::configure(basePath: dirname(__DIR__))
    ->withRouting(
        web: __DIR__.'/../routes/web.php',
        api: __DIR__.'/../routes/api.php',
        commands: __DIR__.'/../routes/console.php',
        health: '/up',
    )
    ->withMiddleware(function (Middleware $middleware): void {
        $middleware->trustProxies(at: '*');
        $middleware->encryptCookies(except: ['appearance', 'sidebar_state']);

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
