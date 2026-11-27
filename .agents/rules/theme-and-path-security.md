# Theme & Path Security

Enforces strict allowlist validation, filesystem confinement, and CSS sanitization for theme settings and file-backed config reads.

## When this applies

- Modifying `AppSettingsService`, `UpdateAppSettingsRequest`, `ThemeInjector`, or any feature reading user-selectable files under `storage/`.
- Interpolating JSON or database values into `<style>`, CSS custom properties, or Inertia shared props.

## Rules

- **CRITICAL**: NEVER interpolate user-supplied or DB-stored identifiers directly into `storage_path()` without strict regex validation (`\A[a-zA-Z0-9_-]{1,64}\z`) AND `realpath()` prefix confinement to the target directory.
- **CRITICAL**: NEVER interpolate raw JSON/DB strings into `<style>` blocks or CSS declarations; validate keys, color/length values, and font-family tokens against strict positive allowlists (fail closed).
- **NEVER** allow malformed, non-array, or type-confused JSON files in `storage/themes/` to throw unhandled `TypeError` or `Array to string conversion` exceptions in `HandleInertiaRequests` shared props.
- **ALWAYS** validate selectable theme IDs in Form Requests with `Rule::in(app(AppSettingsService::class)->availableThemeIds())` and anchor PCRE patterns with `\A...\z` (never bare `$`, which permits trailing newlines).
- **ALWAYS** cover path traversal, CSS/`<style>` injection, and malformed-JSON DoS regressions in `tests/Feature/ThemeSecurityTest.php`.
