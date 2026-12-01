<?php

namespace App\Services;

use App\Models\User;
use App\Services\Api\ApiKeyService;
use Illuminate\Auth\SessionGuard;
use Illuminate\Support\Facades\Auth;
use Illuminate\Support\Facades\Cookie;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;
use Illuminate\Support\Str;

class UserSessionService
{
    public function __construct(private ApiKeyService $apiKeys) {}

    /**
     * Revoke every database session, "remember me" token, and cached API key
     * auth entry for the user, optionally keeping the session the request is
     * running in.
     *
     * Use this whenever a credential or the account identity changes
     * (password change/reset, email change, admin edits) so a stolen
     * session, recaller cookie, or cached API key record cannot outlive the
     * change.
     */
    public function revokeAll(
        User $user,
        ?string $exceptSessionId = null,
        bool $forgetRecallerCookie = false,
    ): int {
        $deleted = $this->deleteSessions($user, $exceptSessionId);

        $this->rotateRememberToken($user, $forgetRecallerCookie);
        $this->apiKeys->flushCacheForUser($user);

        return $deleted;
    }

    /**
     * Delete the user's database-backed sessions, except the given one.
     */
    public function deleteSessions(User $user, ?string $exceptSessionId = null): int
    {
        if (! $this->supportsManagedSessions()) {
            return 0;
        }

        return DB::connection($this->sessionConnection())
            ->table($this->sessionTable())
            ->where('user_id', $user->id)
            ->when(
                $exceptSessionId !== null,
                fn ($query) => $query->where('id', '!=', $exceptSessionId),
            )
            ->delete();
    }

    /**
     * Rotate users.remember_token so every outstanding recaller cookie is
     * invalidated, and optionally queue the current browser's recaller
     * cookie for removal.
     */
    public function rotateRememberToken(User $user, bool $forgetRecallerCookie = false): void
    {
        $token = Str::random(60);
        $user->setRememberToken($token);

        $guard = Auth::guard('web');

        if ($guard instanceof SessionGuard) {
            $guard->getProvider()->updateRememberToken($user, $token);

            if ($forgetRecallerCookie) {
                Cookie::queue(Cookie::forget($guard->getRecallerName()));
            }

            return;
        }

        $user->save();
    }

    public function sessionConnection(): ?string
    {
        $connection = config('session.connection');

        return is_string($connection) && $connection !== ''
            ? $connection
            : null;
    }

    public function sessionTable(): string
    {
        return (string) config('session.table', 'sessions');
    }

    public function supportsManagedSessions(): bool
    {
        return config('session.driver') === 'database'
            && Schema::connection($this->sessionConnection())
                ->hasTable($this->sessionTable());
    }
}
