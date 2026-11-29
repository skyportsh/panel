<?php

namespace App\Http\Middleware;

use App\Models\User;
use App\Services\Api\ApiKeyAuthenticationService;
use App\Services\Api\ApiKeyService;
use Closure;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Log;
use Illuminate\Support\Facades\RateLimiter;
use Illuminate\Support\Str;
use Symfony\Component\HttpFoundation\Response;

class AuthenticateApiKey
{
    public function __construct(
        private ApiKeyAuthenticationService $authenticationService,
    ) {}

    /**
     * @param  Closure(Request): Response  $next
     */
    public function handle(Request $request, Closure $next, string $scope = 'client'): Response
    {
        $requestId = $this->resolveRequestId($request);
        $request->attributes->set('api_request_id', $requestId);

        $clientIp = (string) ($request->ip() ?: 'unknown');
        $parsed = is_string($request->bearerToken()) ? ApiKeyService::parseToken($request->bearerToken()) : null;
        $identifier = $parsed['identifier'] ?? null;

        $ipLimiterKey = "api:auth_fail:ip:{$clientIp}";
        $idLimiterKey = $identifier !== null ? "api:auth_fail:id:{$identifier}" : null;

        $maxIpFailures = max(1, (int) config('api.rate_limits.auth_failures_per_ip', 30));
        $maxIdFailures = max(1, (int) config('api.rate_limits.auth_failures_per_identifier', 15));

        if (
            RateLimiter::tooManyAttempts($ipLimiterKey, $maxIpFailures)
            || ($idLimiterKey !== null && RateLimiter::tooManyAttempts($idLimiterKey, $maxIdFailures))
        ) {
            $retryAfter = max(
                RateLimiter::availableIn($ipLimiterKey),
                $idLimiterKey !== null ? RateLimiter::availableIn($idLimiterKey) : 0,
                1,
            );

            Log::warning('API authentication throttled due to repeated failures.', [
                'request_id' => $requestId,
                'ip' => $clientIp,
                'scope' => $scope,
                'identifier' => $identifier,
                'path' => $request->path(),
                'retry_after' => $retryAfter,
            ]);

            return $this->throttledResponse($requestId, $retryAfter);
        }

        $result = $this->authenticationService->authenticate($request, $scope);

        if ($result['status'] !== 'ok' || $result['apiKey'] === null || $result['user'] === null) {
            RateLimiter::hit($ipLimiterKey, 60);

            if ($idLimiterKey !== null) {
                RateLimiter::hit($idLimiterKey, 60);
            }

            Log::warning('API authentication failed.', [
                'request_id' => $requestId,
                'ip' => $clientIp,
                'scope' => $scope,
                'status' => $result['status'],
                'identifier' => $identifier,
                'path' => $request->path(),
            ]);

            return $this->failureResponse($result['status'], $result['message'], $requestId);
        }

        $user = $result['user'];
        $apiKey = $result['apiKey'];

        $request->attributes->set('api_key', $apiKey);
        $request->setUserResolver(static fn (?string $guard = null): User => $user);

        return $next($request);
    }

    private function throttledResponse(string $requestId, int $retryAfter): JsonResponse
    {
        $message = 'Too many failed API authentication attempts. Please retry later.';

        $response = response()->json([
            'message' => $message,
            'errors' => [
                [
                    'code' => 'TooManyRequestsHttpException',
                    'status' => (string) Response::HTTP_TOO_MANY_REQUESTS,
                    'detail' => $message,
                ],
            ],
        ], Response::HTTP_TOO_MANY_REQUESTS);

        $response->headers->set('Retry-After', (string) $retryAfter);
        $response->headers->set('X-Request-Id', $requestId);
        $response->headers->set('X-Content-Type-Options', 'nosniff');
        $response->headers->set('Cache-Control', 'no-store, private');

        return $response;
    }

    private function failureResponse(string $status, string $message, string $requestId): JsonResponse
    {
        [$httpStatus, $code] = match ($status) {
            'missing', 'invalid', 'expired', 'revoked' => [Response::HTTP_UNAUTHORIZED, 'AuthenticationException'],
            'scope_mismatch', 'suspended', 'forbidden_admin', 'forbidden_ip' => [Response::HTTP_FORBIDDEN, 'AuthorizationException'],
            default => [Response::HTTP_UNAUTHORIZED, 'AuthenticationException'],
        };

        $response = response()->json([
            'message' => $message,
            'errors' => [
                [
                    'code' => $code,
                    'status' => (string) $httpStatus,
                    'detail' => $message,
                ],
            ],
        ], $httpStatus);

        if ($httpStatus === Response::HTTP_UNAUTHORIZED) {
            $response->headers->set('WWW-Authenticate', 'Bearer realm="Skyport API"');
        }

        $response->headers->set('X-Request-Id', $requestId);
        $response->headers->set('X-Content-Type-Options', 'nosniff');
        $response->headers->set('Cache-Control', 'no-store, private');

        return $response;
    }

    private function resolveRequestId(Request $request): string
    {
        $provided = $request->headers->get('X-Request-Id');

        if (is_string($provided) && preg_match('/\A[a-zA-Z0-9._-]{1,64}\z/', $provided) === 1) {
            return $provided;
        }

        return (string) Str::uuid();
    }
}
