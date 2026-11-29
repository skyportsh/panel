<?php

namespace App\Http\Middleware;

use App\Models\ApiKey;
use Closure;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

class RequireApiPermission
{
    /**
     * @param  Closure(Request): Response  $next
     */
    public function handle(Request $request, Closure $next, string ...$permissions): Response
    {
        /** @var ApiKey|null $apiKey */
        $apiKey = $request->attributes->get('api_key');

        if (! $apiKey instanceof ApiKey) {
            return $this->forbidden('API authentication context is missing.');
        }

        if ($permissions === []) {
            return $next($request);
        }

        foreach ($permissions as $permission) {
            if ($apiKey->hasPermission($permission)) {
                return $next($request);
            }
        }

        return $this->forbidden(sprintf(
            'This API key does not have the required permission (%s).',
            implode(' or ', $permissions),
        ));
    }

    private function forbidden(string $detail): Response
    {
        return response()->json([
            'message' => $detail,
            'errors' => [
                [
                    'code' => 'AuthorizationException',
                    'status' => (string) Response::HTTP_FORBIDDEN,
                    'detail' => $detail,
                ],
            ],
        ], Response::HTTP_FORBIDDEN);
    }
}
