<?php

namespace App\Http\Middleware;

use App\Models\User;
use Closure;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Auth;
use Symfony\Component\HttpFoundation\Response;

class EnsureUserIsNotSuspended
{
    /**
     * Handle an incoming request.
     *
     * @param  Closure(Request): (Response)  $next
     */
    public function handle(
        Request $request,
        Closure $next,
    ): Response|RedirectResponse {
        $user = $request->user();

        if (! $user) {
            return $next($request);
        }

        $isImpersonating = $request->hasSession() && $request->session()->has('impersonator_id');

        if ($isImpersonating) {
            $impersonator = User::query()->find($request->session()->get('impersonator_id'));

            if (! $impersonator || ! $impersonator->is_admin || $impersonator->isSuspended()) {
                Auth::logoutCurrentDevice();

                $request->session()->invalidate();
                $request->session()->regenerateToken();

                return to_route('login')->withErrors([
                    'email' => 'This account is suspended.',
                ]);
            }
        }

        if (! $user->isSuspended()) {
            return $next($request);
        }

        if ($isImpersonating) {
            Auth::logoutCurrentDevice();
        } else {
            Auth::logout();
        }

        $request->session()->invalidate();
        $request->session()->regenerateToken();

        return to_route('login')->withErrors([
            'email' => 'This account is suspended.',
        ]);
    }
}
