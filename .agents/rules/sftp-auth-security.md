# SFTP Auth Security

Enforces per-account brute-force rate limiting and collation-safe credential lookups on daemon SFTP authentication (`POST /api/daemon/sftp/auth`).

## When this applies

- Modifying `Daemon\SftpAuthController`, `routes/api.php` (`daemon.sftp.auth`), or SFTP authentication tests (`tests/Feature/SftpAuthTest.php`).

## Rules

- **CRITICAL**: ALWAYS validate the daemon bearer secret (`401`) BEFORE reading or mutating any per-account `RateLimiter` state so unauthenticated callers cannot lock out accounts.
- **CRITICAL**: ALWAYS normalize the parsed email (`Str::lower(trim($email))`) and verify exact PHP-side equality (`Str::lower($user->email) === $email`) after the DB query so MySQL/MariaDB `utf8mb4_unicode_ci` collation-ignorable characters (e.g. `\u{200B}`) cannot match an account under distinct throttle keys.
- **CRITICAL**: ALWAYS enforce BOTH an email-keyed (`sftp-auth|email:...` with `trim(Str::transliterate(...))`, excluding `server_id` and `node_id`) and a user-ID-keyed (`sftp-auth|user:{id}`) rate limit (5 attempts / 60s), pre-hitting BEFORE `Hash::check()` to eliminate concurrent bcrypt TOCTOU bursts.
- **ALWAYS** clear both rate-limit keys ONLY on full `200 OK` authentication (never on `403` suspended/missing-server/no-access responses) so legitimate multi-connection SFTP clients are unaffected while failed or unauthorized attempts remain throttled.
- **ALWAYS** return `429 Too Many Requests` with `Retry-After` clamped to `max(1, RateLimiter::availableIn(...))`.
- **ALWAYS** cover 5-attempt lockout, `server_id`/case/Unicode-ZWSP bypass resistance, cross-account isolation, invalid-daemon-secret isolation, decay recovery, and valid-login reset in `tests/Feature/SftpAuthTest.php`.
