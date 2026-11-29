# API Security & Permissions

Enforces prefix-isolated Bearer authentication, SHA-256 hash-only key storage, dual-layer server permission intersection, anti-escalation, OpenAPI route parity, and Octane-safe caching across Skyport API v1.

## When this applies

- Modifying `config/api.php`, `routes/api_v1.php`, `bootstrap/app.php` (API priority/exception handling), `app/Models/ApiKey.php`, `app/Services/Api/*`, `app/Http/Middleware/AuthenticateApiKey.php`, `app/Http/Middleware/RequireApiPermission.php`, `app/Http/Middleware/ApiSecurityHeaders.php`, `app/Http/Controllers/Api/V1/*`, `app/Http/Controllers/{Settings,Admin}/ApiKeysController.php`, or `docs/API.md`.

## Rules

- **CRITICAL**: Keep Client (`skp_c_`) and Application (`skp_a_`) tokens strictly isolated by route prefix (`api.auth:client` vs `api.auth:application`), store only `token_hash` (SHA-256) and 16-char `identifier` (never plaintext secrets after creation), compare hashes with `hash_equals()`, and enforce live `user.is_admin` + non-suspended status on every authenticated API call.
- **CRITICAL**: Maintain middleware execution priority in `bootstrap/app.php`: `AuthenticateApiKey` MUST run before `ThrottleRequests`, `ThrottleRequestsWithRedis`, and `SubstituteBindings` so `$request->attributes->get('api_key')` is available before per-key rate limiting and route model binding.
- **CRITICAL**: Enforce dual-layer intersection on every Client server endpoint (`AuthorizesApiServerAccess`): `(User/ServerUser access) ∩ (ApiKey permissions) ∩ (allowed_servers) ∩ (allowed_ips)`. Keep `allowed_servers` fail-closed (`null` = unrestricted, `[]` = none), gate `database.view_password` on both layers, and withhold the daemon WebSocket `'power'` alias unless all four individual power controls are present.
- **CRITICAL**: Enforce subset anti-escalation via `ApiPermissionRegistry::isSubsetOf()` whenever creating or modifying API keys through the API, disallowing privilege expansion beyond the parent key's permissions or `allowed_servers` scope.
- **CRITICAL**: Evict cached `api_keys` auth records immediately on key update/revocation/deletion and on user role, suspension, or deletion changes (`Admin\UsersController`, `UserDeletionService`, `ApiKeyService`). Cache only raw scalar attribute arrays (compatible with `serializable_classes: false`) and keep all API/domain services free of request-scoped constructor dependencies (Octane-safe, verified by `OctaneCompatibilityTest`).
- **ALWAYS** keep `OpenApiSpecificationService::build()['paths']` in 100% parity with `Route::getRoutes()` under `api/v1/*`, keep `docs/API.md` synchronized with any route or permission changes, and use `Hash::check()` (not Laravel's session `'current_password'` rule) on stateless token-authenticated endpoints.
