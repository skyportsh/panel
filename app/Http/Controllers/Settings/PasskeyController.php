<?php

namespace App\Http\Controllers\Settings;

use App\Http\Controllers\Controller;
use App\Http\Requests\Settings\StorePasskeyRequest;
use App\Models\Passkey;
use App\Support\WebAuthn\PasskeyService;
use Closure;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Routing\Controllers\HasMiddleware;
use Illuminate\Routing\Controllers\Middleware;
use Symfony\Component\HttpFoundation\Response;

class PasskeyController extends Controller implements HasMiddleware
{
    public function __construct(private PasskeyService $passkeyService) {}

    /**
     * Passkeys are durable credentials that bypass both the password and
     * TOTP, so they may never be managed from an impersonated session and
     * always require a fresh password confirmation. The front-end handles
     * the JSON 423 response by prompting for the password in place.
     *
     * @return array<int, Middleware>
     */
    public static function middleware(): array
    {
        return [
            new Middleware(static function (Request $request, Closure $next): mixed {
                if ($request->session()->has('impersonator_id')) {
                    return response()->json([
                        'message' => 'Passkeys cannot be managed while impersonating another user.',
                    ], Response::HTTP_FORBIDDEN);
                }

                return $next($request);
            }),
            new Middleware('password.confirm'),
        ];
    }

    public function create(Request $request): JsonResponse
    {
        return response()->json(
            $this->passkeyService->registrationOptions(
                $request->user(),
                $request->session(),
            ),
        );
    }

    public function store(StorePasskeyRequest $request): JsonResponse
    {
        $passkey = $this->passkeyService->register(
            $request->user(),
            $request->session(),
            $request->validated(),
        );

        return response()->json(
            [
                'passkey' => [
                    'created_at' => $passkey->created_at?->toIso8601String(),
                    'id' => $passkey->id,
                    'last_used_at' => $passkey->last_used_at?->toIso8601String(),
                    'name' => $passkey->name,
                ],
            ],
            Response::HTTP_CREATED,
        );
    }

    public function destroy(Request $request, Passkey $passkey): Response
    {
        abort_unless(
            $passkey->user()->is($request->user()),
            Response::HTTP_NOT_FOUND,
        );

        $passkey->delete();

        return response()->noContent();
    }
}
