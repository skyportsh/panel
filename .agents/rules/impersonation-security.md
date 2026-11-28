# Impersonation Security

Enforces strict privilege boundaries, full session isolation, and audit attribution across admin user impersonation transitions.

## When this applies

- Modifying `Admin\UsersController::impersonate()`, `stopImpersonating()`, `EnsureUserIsNotSuspended`, `RecordUserActivity`, or any UI/route interacting with `impersonator_id`.

## Rules

- **CRITICAL**: NEVER allow impersonating another administrator (`$user->is_admin`), yourself, a suspended user (`$user->isSuspended()`), or starting nested impersonation (`$request->session()->has('impersonator_id')`).
- **CRITICAL**: ALWAYS call `$request->session()->invalidate()` and `$request->session()->regenerateToken()` on principal switches (`impersonate()` and `stopImpersonating()`) so `auth.password_confirmed_at`, `url.intended`, `recent_server_ids`, and challenge keys never cross principal boundaries; return `Inertia::location(...)` so Inertia performs a full reload and refreshes `<meta name="csrf-token">`.
- **CRITICAL**: ALWAYS re-verify the original impersonator in both `stopImpersonating()` and `EnsureUserIsNotSuspended` (exists, still `is_admin`, not suspended). On failure, call `Auth::logoutCurrentDevice()` (never `Auth::logout()`, which rotates the innocent target user's `remember_token`), invalidate the session, regenerate the CSRF token, and redirect to `login`.
- **ALWAYS** forget the recaller cookie (`Auth::guard('web')->getRecallerName()`) when starting impersonation and preserve `impersonator_id` in `RecordUserActivity` context while attributing `admin.stop-impersonating` to the restored admin.
- **ALWAYS** cover privilege boundaries, cross-principal `auth.password_confirmed_at` clearing, Inertia `409` location headers, and fail-closed revocation in `tests/Feature/Admin/UsersTest.php`.
