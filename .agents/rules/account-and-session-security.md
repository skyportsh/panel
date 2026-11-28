# Account & Session Security

Enforces password-confirmed email changes, lowercase email normalization, complete session + recaller token revocation, and impersonation isolation in user settings.

## When this applies

- Modifying `ProfileController`, `ProfileUpdateRequest`, `SessionsController`, `routes/settings.php`, `RecordUserActivity`, `resources/js/pages/settings/profile.tsx`, or `resources/js/pages/settings/sessions.tsx`.

## Rules

- **CRITICAL**: NEVER allow changing a user's email address in `ProfileController::update()` without validating `current_password` via `ProfileUpdateRequest::currentPasswordRules()`. Normalize submitted `email` with `mb_strtolower(trim(...))` in `prepareForValidation()` so case-only changes never lock out Fortify's lowercase login lookup, clear `email_verified_at` when the email actually changes, and only fill `['name', 'email']` from `$request->safe()`.
- **CRITICAL**: ALWAYS rotate `users.remember_token` via `SessionGuard::getProvider()->updateRememberToken()` and queue `Cookie::forget($guard->getRecallerName())` whenever revoking sessions in `SessionsController::destroy()` (only when `$deleted > 0`) or `destroyOthers()` (even when 0 other rows exist, to invalidate leaked recaller cookies).
- **CRITICAL**: NEVER allow `SessionsController` (`edit`, `destroy`, `destroyOthers`) to list or revoke sessions while `$request->session()->has('impersonator_id')` — impersonating an account must never destroy the target user's active sessions or rotate their `remember_token`.
- **ALWAYS** query and inspect sessions through `config('session.connection')` and `config('session.table', 'sessions')`, filter `edit()` by `session.lifetime`, redact the `{session}` parameter and path in `RecordUserActivity`, and keep `throttle` middleware on `profile.update`, `profile.destroy`, `sessions.destroy`, and `sessions.destroy-others`.
- **ALWAYS** cover email-change password confirmation, rate limiting, recaller invalidation (with `Auth::forgetGuards()` + positive control), impersonation blocking, and session ID redaction in `tests/Feature/Settings/ProfileUpdateTest.php` and `tests/Feature/Settings/SessionsTest.php`.
