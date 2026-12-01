<?php

namespace App\Actions\Fortify;

use App\Concerns\PasswordValidationRules;
use App\Models\User;
use App\Services\UserSessionService;
use Illuminate\Support\Facades\Validator;
use Laravel\Fortify\Contracts\ResetsUserPasswords;

class ResetUserPassword implements ResetsUserPasswords
{
    use PasswordValidationRules;

    public function __construct(private UserSessionService $userSessions) {}

    /**
     * Validate and reset the user's forgotten password, then revoke every
     * passkey, session, remember token, and cached API key entry since a
     * reset implies the old credentials may be compromised.
     *
     * @param  array<string, string>  $input
     */
    public function reset(User $user, array $input): void
    {
        Validator::make($input, [
            'password' => $this->passwordRules(),
        ])->validate();

        $user
            ->forceFill([
                'password' => $input['password'],
            ])
            ->save();

        $user->passkeys()->delete();

        $this->userSessions->revokeAll($user);
    }
}
