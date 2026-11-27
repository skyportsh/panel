# Telemetry Security

Prevents hardcoded telemetry secrets in open-source client code and unsanitized `laravel.log` exfiltration.

## When this applies

- Modifying `TelemetryService`, `TelemetryReport`, `config/telemetry.php`, `AppSettingsService::telemetryEnabled()`, or any scheduled/background telemetry sender.

## Rules

- **CRITICAL**: NEVER embed static API keys, bearer tokens, or secrets in `TelemetryService` or any tracked file — public open-source panels send anonymous telemetry without an `Authorization` header.
- **CRITICAL**: ALWAYS sanitize every error message through `TelemetryService::sanitizeErrorMessage()` BEFORE grouping in `TelemetryReport` AND inside `TelemetryService::reportHeartbeat()` / `reportError()`. Never transmit raw `laravel.log` lines, Monolog JSON context, SQL queries, tokens, URL credentials/queries/fragments, emails, IPs, or filesystem paths.
- **CRITICAL**: NEVER call `env()` outside `config/` files (use `config('telemetry.*')`); keep `SKYPORT_TELEMETRY_ENABLED` commented in `.env.example` so the admin UI toggle works out of the box.
- **ALWAYS** chain `->withoutRedirecting()` on outbound telemetry `Http` requests, require HTTPS (allowing `http` only for loopback hosts), and reject endpoint userinfo/query/fragment.
- **ALWAYS** keep `TelemetryService::sanitizeErrorMessage()` idempotent and cover redirect suppression and log redaction regressions in `tests/Feature/TelemetrySecurityTest.php`.
