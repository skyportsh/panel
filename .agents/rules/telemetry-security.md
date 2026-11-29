# Telemetry Security

Prevents hardcoded telemetry secrets in open-source client code, unsanitized `laravel.log` exfiltration, and node/user PII leaks.

## When this applies

- Modifying `TelemetryService`, `TelemetryReport`, `NodeHeartbeatService`, `HeartbeatDaemonRequest`, `config/telemetry.php`, `AppSettingsService::telemetryEnabled()`, or any scheduled/background telemetry sender.

## Rules

- **CRITICAL**: NEVER embed static API keys, bearer tokens, or secrets in `TelemetryService` or any tracked file — public open-source panels send anonymous telemetry without an `Authorization` header.
- **CRITICAL**: NEVER include PII, hostnames (`fqdn`), node `name`, IP addresses, user emails, or raw `daemon_uuid` / `APP_KEY` values in telemetry payloads; ALWAYS hash `instance_id` (`sha256(APP_KEY)`) and per-node `node_id` (`sha256(APP_KEY . ':node:' . $node->id)`), and cap `nodes` at `MAX_NODES_PER_REPORT` (`100`).
- **CRITICAL**: ALWAYS sanitize every error message through `TelemetryService::sanitizeErrorMessage()` BEFORE grouping in `TelemetryReport` AND inside `TelemetryService::reportHeartbeat()` / `reportError()`. Never transmit raw `laravel.log` lines, Monolog JSON context, SQL queries, tokens, URL credentials/queries/fragments, emails, IPs, or filesystem paths.
- **CRITICAL**: NEVER call `env()` outside `config/` files (use `config('telemetry.*')`); keep `SKYPORT_TELEMETRY_ENABLED` commented in `.env.example` so the admin UI toggle works out of the box.
- **ALWAYS** chain `->withoutRedirecting()` on outbound telemetry `Http` requests, require HTTPS (allowing `http` only for loopback hosts), and reject endpoint userinfo/query/fragment.
- **ALWAYS** keep `telemetry:report --dry-run` using `TelemetryService::buildHeartbeatPayload()` / `buildInstallPayload()` so local inspection matches wire payloads, keep `TelemetryService::sanitizeErrorMessage()` idempotent, and cover redirect suppression, log redaction, and node PII exclusion in `tests/Feature/TelemetrySecurityTest.php`.
