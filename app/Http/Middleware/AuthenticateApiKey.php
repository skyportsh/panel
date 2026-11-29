<?php

namespace App\Http\Middleware;

use App\Models\User;
use App\Services\Api\ApiKeyAuthenticationService;
use Closure;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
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

        $result = $this->authenticationService->authenticate($request, $scope);

        if ($result['status'] !== 'ok' || $result['apiKey'] === null || $result['user'] === null) {
            return $this->failureResponse($result['status'], $result['message'], $requestId);
        }

        $user = $result['user'];
        $apiKey = $result['apiKey'];

        $request->attributes->set('api_key', $apiKey);
        $request->setUserResolver(static fn (?string $guard = null): User => $user);

        return $next($request);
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
