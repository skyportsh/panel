<?php

namespace App\Http\Controllers\Settings;

use App\Http\Controllers\Controller;
use App\Http\Requests\Settings\PasswordUpdateRequest;
use App\Http\Requests\Settings\TwoFactorAuthenticationRequest;
use App\Services\UserSessionService;
use Illuminate\Http\RedirectResponse;
use Illuminate\Support\Facades\Redirect;
use Inertia\Inertia;
use Inertia\Response;
use Laravel\Fortify\Features;

class SecurityController extends Controller
{
    public function __construct(private UserSessionService $userSessions) {}

    /**
     * Show the user's security settings page.
     */
    public function edit(TwoFactorAuthenticationRequest $request): Response
    {
        $props = [
            'canManageTwoFactor' => Features::canManageTwoFactorAuthentication(),
            'passkeys' => $request
                ->user()
                ->passkeys()
                ->latest()
                ->get()
                ->map(
                    fn ($passkey): array => [
                        'created_at' => $passkey->created_at?->toIso8601String(),
                        'id' => $passkey->id,
                        'last_used_at' => $passkey->last_used_at?->toIso8601String(),
                        'name' => $passkey->name,
                    ],
                )
                ->all(),
        ];

        if (Features::canManageTwoFactorAuthentication()) {
            $request->ensureStateIsValid();

            $props['twoFactorEnabled'] = $request
                ->user()
                ->hasEnabledTwoFactorAuthentication();
            $props['requiresConfirmation'] = Features::optionEnabled(
                Features::twoFactorAuthentication(),
                'confirm',
            );
        }

        return Inertia::render('settings/security', $props);
    }

    /**
     * Update the user's password and sign out every other session.
     */
    public function update(PasswordUpdateRequest $request): RedirectResponse
    {
        $user = $request->user();

        $user->update([
            'password' => $request->password,
        ]);

        $this->userSessions->revokeAll(
            $user,
            exceptSessionId: $request->session()->getId(),
            forgetRecallerCookie: true,
        );

        return Redirect::back();
    }
}
