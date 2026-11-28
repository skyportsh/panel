# Protocol Versioning

Decouples Skyport Panel and `skyportd` release versions from wire-protocol compatibility checks.

## When this applies

- Modifying daemon-facing routes, requests, services, WebSocket token payloads, or `PanelVersionService`.
- Updating `config/app.php`, `composer.json`, `package.json`, or `.env.example` version settings.

## Rules

- **CRITICAL**: NEVER compare `config('app.version')` or app version strings (`1.0.0-alphaX`) for daemon compatibility; ALWAYS validate `protocol_version` (integer) via `PanelVersionService::ensureCompatible(int $daemonProtocolVersion)`.
- **CRITICAL**: ALWAYS include `'protocol_version' => config('app.protocol_version')` alongside `'panel_version' => config('app.version')` on every Panel -> `skyportd` HTTP request, query string, and WebSocket token payload.
- **CRITICAL**: NEVER introduce a breaking change to daemon endpoints, payloads, or WebSocket auth without incrementing `PROTOCOL_VERSION` (`config/app.php` + `PanelVersionService::PROTOCOL_VERSION`) and `skyportd`'s `PROTOCOL_VERSION` together.
- **ALWAYS** keep `config/app.php`'s `'version'` falling back to `composer.json`'s `version` (only `'1.0.0-dev'` if unreadable) and NEVER add `APP_VERSION` to `.env.example` or `environment:setup`.
- **ALWAYS** keep `composer.json` and `package.json` `"version"` fields in sync when cutting a panel release (remember `.github/workflows/release.yml` tags `v<version>` on push to `main`).
