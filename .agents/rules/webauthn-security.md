# WebAuthn Security

Enforces trusted server-side Relying Party configuration and mandatory User Verification (`UV`) across WebAuthn passkey registration and authentication.

## When this applies

- Modifying `App\Support\WebAuthn\*`, `PasskeyAuthenticationController`, `Settings\PasskeyController`, `config/webauthn.php`, or any passkey auth/registration flow.

## Rules

- **CRITICAL**: NEVER derive WebAuthn `rpId` or allowed `origin` values from request headers (`$request->getHost()`, `$request->getSchemeAndHttpHost()`, `Host`, or `X-Forwarded-*`), especially with `trustProxies(at: '*')`. ALWAYS resolve `rpId` and allowed origins strictly from server configuration (`config/webauthn.php` falling back to `config('app.url')`) and bind `rp_id` into the ceremony session.
- **CRITICAL**: NEVER accept passkey assertions or attestations without verifying BOTH User Presence (`UP`, `0x01`) AND User Verification (`UV`, `0x04`) in `authenticatorData['flags']`. Passwordless passkey login without `UV` bypasses TOTP 2FA.
- **ALWAYS** request `'userVerification' => 'required'` in both registration and authentication options.
- **ALWAYS** compare WebAuthn challenges with `hash_equals()`, reject `crossOrigin === true`, enforce strict `http`/`https` origin normalization (no path/userinfo/query/fragment on `clientDataJSON.origin`), and clear stale `login.id`/`login.remember` session keys on passkey login.
- **ALWAYS** keep tests in `tests/Feature/PasskeyAuthenticationTest.php` and `tests/Feature/PasskeyManagementTest.php` covering spoofed `Host`/`X-Forwarded-*` headers, missing `UV` (`0x01`/`0x41`) rejection against TOTP-enabled accounts, and cross-origin rejection.
