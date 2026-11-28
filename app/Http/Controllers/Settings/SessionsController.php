<?php

namespace App\Http\Controllers\Settings;

use App\Http\Controllers\Controller;
use App\Models\User;
use Illuminate\Auth\SessionGuard;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Auth;
use Illuminate\Support\Facades\Cookie;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Redirect;
use Illuminate\Support\Facades\Schema;
use Illuminate\Support\Str;
use Inertia\Inertia;
use Inertia\Response;

class SessionsController extends Controller
{
    public function edit(Request $request): Response
    {
        if ($request->session()->has('impersonator_id')) {
            return Inertia::render('settings/sessions', [
                'canManageSessions' => false,
                'sessionManagementNotice' => 'Session management is disabled while impersonating another user.',
                'sessions' => [],
            ]);
        }

        if (! $this->supportsManagedSessions()) {
            return Inertia::render('settings/sessions', [
                'canManageSessions' => false,
                'sessionManagementNotice' => 'Session management is only available when the database session driver is enabled.',
                'sessions' => [],
            ]);
        }

        $currentSessionId = $request->session()->getId();
        $activeThreshold = now()
            ->subMinutes((int) config('session.lifetime', 120))
            ->timestamp;

        $sessions = DB::connection($this->sessionConnection())
            ->table($this->sessionTable())
            ->where('user_id', $request->user()->id)
            ->where('last_activity', '>=', $activeThreshold)
            ->orderByDesc('last_activity')
            ->get()
            ->map(
                fn (object $session): array => [
                    'id' => $session->id,
                    'ip_address' => $session->ip_address,
                    'user_agent' => $session->user_agent,
                    'last_activity' => Carbon::createFromTimestamp(
                        (int) $session->last_activity,
                    )->diffForHumans(),
                    'is_current' => $session->id === $currentSessionId,
                ],
            );

        return Inertia::render('settings/sessions', [
            'canManageSessions' => true,
            'sessionManagementNotice' => null,
            'sessions' => $sessions,
        ]);
    }

    public function destroy(
        Request $request,
        string $sessionId,
    ): RedirectResponse {
        if ($request->session()->has('impersonator_id')) {
            return Redirect::back()->withErrors([
                'session' => 'Session management is disabled while impersonating another user.',
            ]);
        }

        if (! $this->supportsManagedSessions()) {
            return Redirect::back()->withErrors([
                'session' => 'Session revocation is only available when the database session driver is enabled.',
            ]);
        }

        $currentSessionId = $request->session()->getId();

        if ($sessionId === $currentSessionId) {
            return Redirect::back()->withErrors([
                'session' => 'You cannot revoke your current session.',
            ]);
        }

        $user = $request->user();

        $deleted = DB::connection($this->sessionConnection())
            ->table($this->sessionTable())
            ->where('id', $sessionId)
            ->where('user_id', $user->id)
            ->delete();

        if ($deleted === 0) {
            return Redirect::back()->withErrors([
                'session' => 'Session not found.',
            ]);
        }

        $this->revokeRecallerTokens($user);

        return Redirect::back()->with('success', 'Session revoked.');
    }

    public function destroyOthers(Request $request): RedirectResponse
    {
        if ($request->session()->has('impersonator_id')) {
            return Redirect::back()->withErrors([
                'session' => 'Session management is disabled while impersonating another user.',
            ]);
        }

        if (! $this->supportsManagedSessions()) {
            return Redirect::back()->withErrors([
                'session' => 'Session revocation is only available when the database session driver is enabled.',
            ]);
        }

        $user = $request->user();
        $currentSessionId = $request->session()->getId();

        DB::connection($this->sessionConnection())
            ->table($this->sessionTable())
            ->where('user_id', $user->id)
            ->where('id', '!=', $currentSessionId)
            ->delete();

        $this->revokeRecallerTokens($user);

        return Redirect::back()->with('success', 'All other sessions revoked.');
    }

    protected function revokeRecallerTokens(User $user): void
    {
        $token = Str::random(60);
        $user->setRememberToken($token);

        $guard = Auth::guard('web');

        if ($guard instanceof SessionGuard) {
            $guard->getProvider()->updateRememberToken($user, $token);
            Cookie::queue(Cookie::forget($guard->getRecallerName()));

            return;
        }

        $user->save();
    }

    protected function sessionConnection(): ?string
    {
        $connection = config('session.connection');

        return is_string($connection) && $connection !== ''
            ? $connection
            : null;
    }

    protected function sessionTable(): string
    {
        return (string) config('session.table', 'sessions');
    }

    protected function supportsManagedSessions(): bool
    {
        return config('session.driver') === 'database'
            && Schema::connection($this->sessionConnection())
                ->hasTable($this->sessionTable());
    }
}
