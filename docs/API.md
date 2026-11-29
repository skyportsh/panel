# Skyport Panel API v1 Documentation

Skyport Panel exposes a versioned, Pterodactyl-inspired REST API under `/api/v1` backed by an **OpenAPI 3.1.0** specification and two strictly isolated token scopes:

- **Client API** (`/api/v1/client/*`) — account, personal API keys, servers, live WebSocket console credentials, file manager, backups, databases, allocations, firewall rules, private interconnects, automation workflows, subusers, and server settings.
- **Application API** (`/api/v1/application/*`) — global infrastructure and administrative control over system overview, users, locations, nodes, node allocations, cargo, depot, servers, database hosts, audit activity, panel settings, and API keys.

Unlike legacy Pterodactyl Client keys that carry full user privileges, **both** Skyport Client API keys and Application API keys enforce granular, wildcard-capable permissions (`resource.action`, `resource.*`, or `*`), CIDR IP allowlists, expiration timestamps, custom rate limits, and optional per-server scoping.

---

## Discovery & Interactive Documentation

| Surface | URL | Auth | Description |
| :--- | :--- | :--- | :--- |
| Health check | `GET /api/v1/health` | Public (`throttle:api-docs`) | API readiness, OpenAPI version, panel version, timestamp |
| OpenAPI 3.1 Schema | `GET /api/v1/openapi.json` | Public (`throttle:api-docs`, ETag cached) | Machine-readable OpenAPI 3.1.0 specification with full schemas |
| Interactive Explorer | `GET /docs/api` | Public UI (guest + panel shell) | Interactive searchable endpoint explorer rendered inside Skyport UI |
| Client Key Manager | `GET /settings/api-keys` | Authenticated web session | Create, inspect, edit, revoke, or delete personal Client API keys |
| Application Key Manager | `GET /admin/api-keys` | Authenticated Admin web session | Create Application API keys and administer keys across the panel |

---

## Authentication & Token Model

### Token Grammar

Every bearer token embeds a cryptographic random 16-character public identifier and a 48-character secret (`Str::random` / CSPRNG):

| Tier | Token Format | Prefix | Scope | Prerequisite |
| :--- | :--- | :--- | :--- | :--- |
| **Client API** | `skp_c_<16-alnum-id>_<48-alnum-secret>` | `skp_c_` | `/api/v1/client/*` | Active, non-suspended user |
| **Application API** | `skp_a_<16-alnum-id>_<48-alnum-secret>` | `skp_a_` | `/api/v1/application/*` | Active, non-suspended user with `is_admin = true` |

- Secrets are shown **once** at creation time and stored exclusively as SHA-256 hashes (`token_hash`) paired with the indexed 16-character `identifier`.
- Authentication compares digests with constant-time `hash_equals()`.
- Keys are cache-backed (`config('api.cache_ttl_seconds')`, default `60s`) for high-throughput panels and automatically evicted upon key update, revocation, deletion, or user account suspension/role change/deletion.
- Prefix isolation is strictly enforced: a `skp_c_` token calling `/api/v1/application/*` or a `skp_a_` token calling `/api/v1/client/*` is rejected with `403 Forbidden`.

### Request Headers

Send the bearer token and JSON accept header on every call:

```http
Authorization: Bearer skp_c_0123456789abcdef_0123456789abcdef0123456789abcdef0123456789abcdef
Accept: application/json
Content-Type: application/json
X-Request-Id: optional-trace-id-up-to-64-chars
```

### Security Response Headers

Every `/api/v1/*` response includes:

- `X-Request-Id` — echoed sanitized request correlation ID (`[a-zA-Z0-9._-]{1,64}`) or generated UUID v4
- `X-Content-Type-Options: nosniff`
- `X-Frame-Options: DENY`
- `Referrer-Policy: no-referrer`
- `Cache-Control: no-store, private` (unless overridden, e.g. `openapi.json` cache headers)
- `Strict-Transport-Security: max-age=31536000; includeSubDomains` (on HTTPS requests)

---

## Granular Permissions & Dual-Layer Authorization

### Permission Matching Syntax

Permissions accept exact keys, domain wildcards, or full wildcard:

- Exact key: `backup.create`, `file.update`, `admin.servers.read`
- Domain wildcard: `file.*`, `backup.*`, `admin.nodes.*`
- Full access wildcard: `*` (also accepts `admin.*` as a domain wildcard on Application keys)

### Client API Server Intersection

On any `/api/v1/client/servers/{server}/*` route, **all four layers** must pass simultaneously (default-deny):

1. **Key IP Allowlist** — If `allowed_ips` is set on the API key, `$request->ip()` must match at least one IPv4, IPv6, or CIDR entry (`203.0.113.0/24`, `2001:db8::/32`).
2. **Key Server Scope** — If `allowed_servers` is non-null, `{server}` must appear in `allowed_servers`. Note: an explicit empty array `[]` denies access to all servers (fail-closed), whereas `null` allows all servers accessible to the user.
3. **API Key Permission** — The API key itself must grant the required permission (e.g. `database.view_password` is also checked before exposing database credentials).
4. **User / Subuser Server Access** — The token owner must own `{server}` (or hold `is_admin = true`), OR be an active `ServerUser` whose assigned server permissions also include the required permission. Owner-only modules (such as workflows and interconnects for non-admin subusers) still require ownership.

```text
Effective Server Permissions = (User / Subuser Server Permissions) ∩ (API Key Permissions)
```

- Calling `GET /api/v1/client/servers/{server}/databases` hides database passwords unless **both** the user and the API key grant `database.view_password`.
- Calling `GET /api/v1/client/servers/{server}/websocket` signs a daemon WebSocket JWT containing only the intersected permissions. The synthetic daemon `'power'` alias is withheld unless the key holds all four individual controls (`control.start`, `control.stop`, `control.restart`, `control.kill`).

### Anti-Privilege Escalation on Key Management

When creating or updating API keys through `/api/v1/client/account/api-keys` or `/api/v1/application/api-keys`:

- The requested permissions must be a subset of the authenticating API key's granted permissions (unless the authenticating key holds `*`).
- A Client API key **cannot** grant itself or another Client key greater permissions, wider `allowed_servers` than itself, or remove server scoping when the parent key is scoped.
- An authenticated user managing Client keys can only scope `allowed_servers` to server IDs that user actually accesses.

---

## Response Envelopes & Error Format

### Single Resource (`200 OK`, `201 Created`)

```json
{
  "object": "server",
  "attributes": {
    "id": 42,
    "name": "survival-eu-1",
    "status": "running"
  },
  "meta": {
    "daemon_synced": true
  }
}
```

### Collection & Pagination (`200 OK`)

Offset pagination (`?page=1&per_page=25`) is used by default. Pass `?pagination=cursor` or `?cursor=<opaque>` for **keyset / cursor pagination** designed for large infrastructure datasets (thousands of servers, allocations, backups, or audit events):

```json
{
  "object": "list",
  "data": [
    {
      "object": "server",
      "attributes": { "id": 42, "name": "survival-eu-1" }
    }
  ],
  "meta": {
    "pagination": {
      "mode": "cursor",
      "count": 1,
      "per_page": 25,
      "next_cursor": "eyJpZCI6NDIsIl9wb2ludHNUb05leHRJdGVtcyI6dHJ1ZX0",
      "previous_cursor": null,
      "has_more_pages": false,
      "links": {
        "next": "https://panel.example.com/api/v1/application/servers?pagination=cursor&cursor=...",
        "previous": null
      }
    }
  }
}
```

Bounds configured in `config/api.php`:
- `per_page`: default `25`, clamped to `1..100`
- Bulk delete / bulk endpoints: capped at `100` IDs per request (`max_bulk_items = 100`)
- Maximum IP/CIDR rules per key: `50`
- Maximum `allowed_servers` per key: `250`
- Maximum active keys per user (Client UI/API self-service): `50`

### Sparse Eager Loading (`?include=`)

Selected endpoints accept comma-separated allowlisted relationships to eliminate N+1 queries and keep payloads small:

| Endpoint | Supported `?include=` values |
| :--- | :--- |
| `GET /api/v1/client/servers` & `/servers/{server}` | `node`, `cargo`, `allocation`, `allocations` |
| `GET /api/v1/application/users` | `api_keys` (counts/metadata) |
| `GET /api/v1/application/nodes` | `location`, `allocations` |
| `GET /api/v1/application/servers` | `user`, `node`, `cargo`, `allocation`, `transfer` |

### Error Envelope

All `/api/v1/*` errors return consistent JSON payloads rather than HTML pages:

```json
{
  "message": "This API key lacks the required permission: server.read.",
  "errors": [
    {
      "code": "AuthorizationException",
      "status": "403",
      "detail": "This API key lacks the required permission: server.read."
    }
  ]
}
```

Validation errors (`422`) populate `source.field`:

```json
{
  "message": "The name field is required.",
  "errors": [
    {
      "code": "ValidationException",
      "status": "422",
      "detail": "The name field is required.",
      "source": { "field": "name" }
    }
  ]
}
```

Standard error codes include: `AuthenticationException` (`401` + `WWW-Authenticate: Bearer realm="Skyport API"`), `AuthorizationException` (`403`), `NotFoundHttpException` (`404`), `MethodNotAllowedHttpException` (`405`), `ValidationException` (`422`), and `TooManyRequestsHttpException` (`429` + `Retry-After` / `X-RateLimit-*` headers).

---

## Rate Limiting & Optimization for Large Infrastructure

### Rate Limits (`throttle:api-v1`)

| Traffic Class | Default Limit (req/min) | Custom Override Cap | Env Variable |
| :--- | :--- | :--- | :--- |
| Client API key (`skp_c_`) | `120` | `2000` (per key `rate_limit`) | `SKYPORT_API_CLIENT_RATE_LIMIT` |
| Application API key (`skp_a_`) | `300` | `2000` (per key `rate_limit`) | `SKYPORT_API_APP_RATE_LIMIT` |
| Unauthenticated / invalid bearer | `30` | — | `SKYPORT_API_UNAUTH_RATE_LIMIT` |
| Public docs & health endpoints | `120` | — | `SKYPORT_API_DOCS_RATE_LIMIT` |

Every authenticated response includes `X-RateLimit-Limit` and `X-RateLimit-Remaining`, and `429` responses include `Retry-After`.

### Performance Design Notes

- **Debounced `last_used_at` writes**: Token usage metadata updates at most once per `60` seconds (`SKYPORT_API_LAST_USED_DEBOUNCE`) via a targeted conditional `UPDATE` rather than synchronous model saves on every request.
- **Octane / Zero-Serialization Cache**: `ApiKeyAuthenticationService` caches raw associative attribute arrays (compatible with `'serializable_classes' => false` in `config/cache.php`) and holds no request-scoped state in service constructors.
- **Composite Indexes**: Migration `2026_11_29_000001_add_large_infra_api_indexes` indexes `(user_id, node_id, id)`, `(node_id, server_id, id)`, `(user_id, created_at)`, `(server_id, status, id)`, and `(server_id, user_id)` for fast filtered pagination at scale.

---

## Complete Endpoint Reference

### Public Discovery Endpoints

| Method | Path | Description |
| :--- | :--- | :--- |
| `GET` | `/api/v1/health` | API readiness status, version metadata, timestamp |
| `GET` | `/api/v1/openapi.json` | Live OpenAPI 3.1.0 specification (ETag + Conditional `304` supported) |

---

### Client API (`/api/v1/client/*`, requires `skp_c_` token)

#### Permissions & Account

| Method | Path | Required Permission | Description |
| :--- | :--- | :--- | :--- |
| `GET` | `/api/v1/client/permissions` | *(any valid `skp_c_` key)* | Return Client API permission catalog & wildcards |
| `GET` | `/api/v1/client/account` | `account.read` | Current authenticated user profile |
| `PATCH` | `/api/v1/client/account` | `account.update` | Update name and/or password-confirmed email (`current_password` required on email change) |
| `PUT` | `/api/v1/client/account/password` | `account.password` | Change password (`current_password`, `password`, `password_confirmation`) |
| `GET` | `/api/v1/client/account/activity` | `account.activity.read` | List personal audit activity (supports `?search=`, `?pagination=cursor`) |
| `GET` | `/api/v1/client/account/sessions` | `account.sessions.read` | List active web sessions |
| `DELETE` | `/api/v1/client/account/sessions/{session}` | `account.sessions.delete` | Revoke another active web session |
| `GET` | `/api/v1/client/account/api-keys` | `account.api_keys.read` | List owned Client API keys |
| `POST` | `/api/v1/client/account/api-keys` | `account.api_keys.create` | Issue new Client API key (subset anti-escalation enforced) |
| `GET` | `/api/v1/client/account/api-keys/{apiKey}` | `account.api_keys.read` | Inspect owned Client API key metadata |
| `PATCH` | `/api/v1/client/account/api-keys/{apiKey}` | `account.api_keys.update` | Update permissions, IPs, allowed servers, rate limit, revocation |
| `DELETE` | `/api/v1/client/account/api-keys/{apiKey}` | `account.api_keys.delete` | Delete owned Client API key |

#### Servers Overview, Console WebSocket & Power

| Method | Path | Required Permission | Description |
| :--- | :--- | :--- | :--- |
| `GET` | `/api/v1/client/servers` | `server.read` | List accessible servers (`?status=`, `?node_id=`, `?search=`, `?scope=all` admin, `?include=`, `?pagination=cursor`) |
| `GET` | `/api/v1/client/servers/{server}` | `server.read` | Show server details & effective permissions (`?include=node,cargo,allocation,allocations`) |
| `GET` | `/api/v1/client/servers/{server}/websocket` | `control.console` | Issue short-lived `skyportd` WebSocket URL and JWT token with intersected permissions |
| `POST` | `/api/v1/client/servers/{server}/power` | `control.{start\|stop\|restart\|kill\|reinstall}` | Send power signal (`start`, `stop`, `restart`, `kill`, `reinstall`) |

**Live Console Flow**:
1. Call `GET /api/v1/client/servers/{server}/websocket` to receive `{ socket, token, expires_at }`.
2. Open WebSocket to `socket` and authenticate with `{ "event": "auth", "args": ["<token>"] }`.
3. Refresh token via `/websocket` before expiration; send commands over WebSocket (`send command`) if the key carries `control.console`.

#### Server Files (`/api/v1/client/servers/{server}/files/*`)

| Method | Path | Required Permission | Description |
| :--- | :--- | :--- | :--- |
| `GET` | `/files/list` | `file.read` | List directory entries (`?path=`) |
| `GET` | `/files/contents` | `file.read` | Read text file contents (`?path=`) |
| `PUT` | `/files/contents` | `file.update` | Write file contents (`path`, `contents`) |
| `POST` | `/files/create-file` | `file.create` | Create new file (`path`, `name`) |
| `POST` | `/files/create-folder` | `file.create` | Create directory (`path`, `name`) |
| `DELETE` | `/files/delete` | `file.delete` | Delete paths (`paths[]`) |
| `PATCH` | `/files/rename` | `file.update` | Rename file or folder (`path`, `name`) |
| `POST` | `/files/move` | `file.update` | Move entries (`paths[]`, `destination`) |
| `POST` | `/files/copy` | `file.create` | Copy files (`paths[]`, `destination`) |
| `PATCH` | `/files/permissions` | `file.update` | Update UNIX mode (`paths[]`, `permissions`) |
| `POST` | `/files/archive` | `file.create` | Create archive (`paths[]`, `name`, optional `path`) |
| `POST` | `/files/extract` | `file.create` | Extract archive (`path`, optional `destination`) |
| `POST` | `/files/upload` | `file.create` | Multipart upload (`path`, `file`) |

#### Backups (`/api/v1/client/servers/{server}/backups/*`)

| Method | Path | Required Permission | Description |
| :--- | :--- | :--- | :--- |
| `GET` | `/backups` | `backup.read` | List server backups + quota summary (`?pagination=cursor`) |
| `POST` | `/backups` | `backup.create` | Trigger new backup (transactional quota lock `Backup::QUOTA_STATUSES`) |
| `GET` | `/backups/{backup}` | `backup.read` | Inspect backup metadata & status |
| `GET` | `/backups/{backup}/download` | `backup.download` | Stream backup archive or signed daemon download |
| `POST` | `/backups/{backup}/restore` | `backup.restore` | Restore server files from completed backup |
| `DELETE` | `/backups/{backup}` | `backup.delete` | Delete backup (blocks deletion while `creating` or `restoring`) |

#### Databases (`/api/v1/client/servers/{server}/databases/*`)

| Method | Path | Required Permission | Description |
| :--- | :--- | :--- | :--- |
| `GET` | `/databases` | `database.read` | List server databases (`password` hidden unless both user & key hold `database.view_password`) |
| `GET` | `/databases/hosts` | `database.read` | List compatible database hosts for the server's node |
| `POST` | `/databases` | `database.create` | Provision database & user (`database_host_id`, `database`, `remote`) |
| `POST` | `/databases/{database}/rotate-password` | `database.update` | Rotate database password |
| `DELETE` | `/databases/{database}` | `database.delete` | Drop database and user on host |

#### Networking, Firewall & Interconnects (`/api/v1/client/servers/{server}/networking/*`)

| Method | Path | Required Permission | Description |
| :--- | :--- | :--- | :--- |
| `GET` | `/networking/allocations` | `allocation.read` | List server IP/port allocations |
| `POST` | `/networking/allocations` | `allocation.create` | Auto-assign free node allocation (`allocation_id` optional) |
| `PATCH` | `/networking/allocations/primary` | `allocation.update` | Switch primary server allocation (`allocation_id`) |
| `DELETE` | `/networking/allocations/{allocation}` | `allocation.delete` | Unassign non-primary allocation |
| `GET` | `/networking/firewall` | `firewall.read` | List firewall rules |
| `POST` | `/networking/firewall` | `firewall.create` | Add firewall rule (`port`, `protocol`, `action`, `cidr`, etc.) |
| `DELETE` | `/networking/firewall/{rule}` | `firewall.delete` | Delete firewall rule |
| `GET` | `/networking/interconnect` | `interconnect.read` or `settings.read` | List private interconnects & eligible servers |
| `POST` | `/networking/interconnect` | `interconnect.create` | Create node-scoped private interconnect (owner/admin) |
| `POST` | `/networking/interconnect/{interconnect}/join` | `interconnect.update` | Join server to interconnect |
| `POST` | `/networking/interconnect/{interconnect}/leave` | `interconnect.update` | Remove server from interconnect |
| `POST` | `/networking/interconnect/{interconnect}/add-server` | `interconnect.update` | Add another owned server (`server_id`) |
| `POST` | `/networking/interconnect/{interconnect}/remove-server` | `interconnect.update` | Remove server (`server_id`) |
| `DELETE` | `/networking/interconnect/{interconnect}` | `interconnect.delete` | Delete interconnect (owner/admin) |

#### Workflows, Subusers & Settings (`/api/v1/client/servers/{server}/*`)

| Method | Path | Required Permission | Description |
| :--- | :--- | :--- | :--- |
| `GET` | `/workflows` | `workflow.read` | List automation workflows (owner/admin) |
| `POST` | `/workflows` | `workflow.create` | Create workflow (`name`, `trigger_type`, `nodes`, `edges`, etc.) |
| `GET` | `/workflows/{workflow}` | `workflow.read` | Show workflow definition |
| `PATCH` | `/workflows/{workflow}` | `workflow.update` | Update workflow definition or enabled state |
| `DELETE` | `/workflows/{workflow}` | `workflow.delete` | Delete workflow |
| `GET` | `/users` | `user.read` | List non-enumerating subusers (exposes email, never user ID or display name) |
| `POST` | `/users` | `user.create` | Invite or grant subuser permissions (owner/admin) |
| `PATCH` | `/users/{serverUser}` | `user.update` | Update subuser permissions (owner/admin) |
| `DELETE` | `/users/{serverUser}` | `user.delete` | Remove subuser access (owner/admin) |
| `GET` | `/settings` | `settings.read` | View server general/startup/SFTP settings |
| `PATCH` | `/settings/general` | `settings.rename` | Rename server (`name`) |
| `PATCH` | `/settings/startup` | `settings.startup` | Switch server `docker_image` (use Application API for startup command & environment variables) |

---

### Application API (`/api/v1/application/*`, requires `skp_a_` token + active Admin)

#### Overview & Users

| Method | Path | Required Permission | Description |
| :--- | :--- | :--- | :--- |
| `GET` | `/overview` | `admin.overview.read` | System version, resource totals, node availability |
| `GET` | `/permissions` | *(any valid `skp_a_` key)* | Return Application + Client permission schemas |
| `GET` | `/users` | `admin.users.read` | List users (`?search=`, `?include=api_keys`, `?pagination=cursor`) |
| `POST` | `/users` | `admin.users.create` | Create user (`name`, `email`, `password`, `is_admin`) |
| `DELETE` | `/users/bulk` | `admin.users.delete` | Bulk delete users (`ids[]`, max `100`, skips caller) |
| `GET` | `/users/{user}` | `admin.users.read` | Show user details |
| `PATCH` | `/users/{user}` | `admin.users.update` | Update user profile / role (evicts key cache) |
| `POST` | `/users/{user}/suspend` | `admin.users.suspend` | Suspend user (immediately invalidates API keys) |
| `POST` | `/users/{user}/unsuspend` | `admin.users.suspend` | Unsuspend user |
| `DELETE` | `/users/{user}` | `admin.users.delete` | Delete user and clean up servers + API key cache |

#### Locations, Nodes & Allocations

| Method | Path | Required Permission | Description |
| :--- | :--- | :--- | :--- |
| `GET` | `/locations` | `admin.locations.read` | List locations (`?search=`, `?pagination=cursor`) |
| `POST` | `/locations` | `admin.locations.create` | Create location |
| `DELETE` | `/locations/bulk` | `admin.locations.delete` | Bulk delete locations (`ids[]`) |
| `GET` | `/locations/{location}` | `admin.locations.read` | Show location |
| `PATCH` | `/locations/{location}` | `admin.locations.update` | Update location |
| `DELETE` | `/locations/{location}` | `admin.locations.delete` | Delete location |
| `GET` | `/nodes` | `admin.nodes.read` | List nodes (`?location_id=`, `?status=`, `?search=`, `?include=location,allocations`) |
| `POST` | `/nodes` | `admin.nodes.create` | Register node |
| `DELETE` | `/nodes/bulk` | `admin.nodes.delete` | Bulk delete nodes (`ids[]`) |
| `GET` | `/nodes/{node}` | `admin.nodes.read` | Show node details |
| `PATCH` | `/nodes/{node}` | `admin.nodes.update` | Update node & push configuration to `skyportd` |
| `DELETE` | `/nodes/{node}` | `admin.nodes.delete` | Delete node |
| `POST` | `/nodes/{node}/configuration-token` | `admin.nodes.configure` | Issue one-time daemon enrollment token |
| `GET` | `/nodes/{node}/allocations` | `admin.allocations.read` | List allocations on node (`?status=free\|assigned`, `?search=`) |
| `POST` | `/nodes/{node}/allocations` | `admin.allocations.create` | Create allocations (`mode=single\|range`, `bind_ip`, `port` or `start_port`/`end_port`) |
| `DELETE` | `/nodes/{node}/allocations/bulk` | `admin.allocations.delete` | Bulk delete unassigned allocations (`ids[]`) |
| `DELETE` | `/nodes/{node}/allocations/{allocation}` | `admin.allocations.delete` | Delete unassigned allocation |

#### Cargo & Depot

| Method | Path | Required Permission | Description |
| :--- | :--- | :--- | :--- |
| `GET` | `/cargo` | `admin.cargo.read` | List cargo definitions |
| `POST` | `/cargo` | `admin.cargo.create` | Create cargo definition |
| `POST` | `/cargo/import` | `admin.cargo.import` | Import `.cargofile` or Pterodactyl JSON egg |
| `DELETE` | `/cargo/bulk` | `admin.cargo.delete` | Bulk delete cargo definitions (`ids[]`) |
| `GET` | `/cargo/{cargo}` | `admin.cargo.read` | Show cargo definition |
| `PATCH` | `/cargo/{cargo}` | `admin.cargo.update` | Update cargo definition |
| `DELETE` | `/cargo/{cargo}` | `admin.cargo.delete` | Delete cargo definition |
| `GET` | `/depot` | `admin.depot.read` | Browse Depot curated catalog |
| `POST` | `/depot/{key}/install` | `admin.depot.install` | Install Depot cargo entry |
| `DELETE` | `/depot/{key}` | `admin.depot.delete` | Uninstall unused Depot cargo |

#### Servers, Database Hosts, Activity, Settings & API Keys

| Method | Path | Required Permission | Description |
| :--- | :--- | :--- | :--- |
| `GET` | `/servers` | `admin.servers.read` | List servers (`?user_id=`, `?node_id=`, `?cargo_id=`, `?status=`, `?search=`, `?include=`) |
| `POST` | `/servers` | `admin.servers.create` | Provision server & sync to `skyportd` |
| `DELETE` | `/servers/bulk` | `admin.servers.delete` | Bulk delete servers (`ids[]`) |
| `GET` | `/servers/{server}` | `admin.servers.read` | Inspect full server configuration |
| `PATCH` | `/servers/{server}` | `admin.servers.update` | Update server limits, owner, primary allocation |
| `PATCH` | `/servers/{server}/startup` | `admin.servers.startup` | Update startup command, image, environment variables |
| `POST` | `/servers/{server}/reinstall` | `admin.servers.reinstall` | Reinstall server on `skyportd` |
| `GET` | `/servers/{server}/install-log` | `admin.servers.install_log` | Fetch server installation output |
| `POST` | `/servers/{server}/transfer` | `admin.servers.transfer` | Start node-to-node transfer |
| `POST` | `/servers/{server}/transfer/cancel` | `admin.servers.transfer` | Cancel active server transfer |
| `DELETE` | `/servers/{server}` | `admin.servers.delete` | Delete server |
| `GET` | `/database-hosts` | `admin.database_hosts.read` | List database hosts |
| `POST` | `/database-hosts` | `admin.database_hosts.create` | Register database host |
| `DELETE` | `/database-hosts/bulk` | `admin.database_hosts.delete` | Bulk delete database hosts (`ids[]`) |
| `GET` | `/database-hosts/{databaseHost}` | `admin.database_hosts.read` | Inspect database host (password never returned) |
| `PATCH` | `/database-hosts/{databaseHost}` | `admin.database_hosts.update` | Update database host |
| `POST` | `/database-hosts/{databaseHost}/test` | `admin.database_hosts.test` | Test live connectivity to host |
| `DELETE` | `/database-hosts/{databaseHost}` | `admin.database_hosts.delete` | Delete unused database host |
| `GET` | `/activity` | `admin.activity.read` | List panel-wide audit events (`?user_id=`, `?action=`, `?search=`) |
| `GET` | `/settings` | `admin.settings.read` | Read global panel configuration |
| `PATCH` | `/settings` | `admin.settings.update` | Update global panel settings |
| `GET` | `/api-keys` | `admin.api_keys.read` | List Application & Client API keys (`?type=`, `?user_id=`, `?search=`) |
| `POST` | `/api-keys` | `admin.api_keys.create` | Issue new Application API key |
| `DELETE` | `/api-keys/bulk` | `admin.api_keys.delete` | Bulk delete API keys (`ids[]`) |
| `GET` | `/api-keys/{apiKey}` | `admin.api_keys.read` | Show API key metadata |
| `PATCH` | `/api-keys/{apiKey}` | `admin.api_keys.update` | Update permissions, IP allowlist, rate limit, revocation |
| `DELETE` | `/api-keys/{apiKey}` | `admin.api_keys.delete` | Delete API key |

---

## Quickstart `curl` Examples

### 1. List Accessible Servers with Cursor Pagination and Eager Includes

```bash
curl -sS "https://panel.example.com/api/v1/client/servers?pagination=cursor&per_page=50&include=node,allocation" \
  -H "Authorization: Bearer ${SKYPORT_CLIENT_KEY}" \
  -H "Accept: application/json"
```

### 2. Send a Power Signal

```bash
curl -sS -X POST "https://panel.example.com/api/v1/client/servers/42/power" \
  -H "Authorization: Bearer ${SKYPORT_CLIENT_KEY}" \
  -H "Accept: application/json" \
  -H "Content-Type: application/json" \
  -d '{"signal":"restart"}'
```

### 3. Create a Scoped Client Sub-Key (Least Privilege)

```bash
curl -sS -X POST "https://panel.example.com/api/v1/client/account/api-keys" \
  -H "Authorization: Bearer ${SKYPORT_CLIENT_KEY}" \
  -H "Accept: application/json" \
  -H "Content-Type: application/json" \
  -d '{
    "name": "CI Backup Agent",
    "permissions": ["server.read", "backup.read", "backup.create"],
    "allowed_servers": [42],
    "allowed_ips": ["198.51.100.10/32"],
    "rate_limit": 60
  }'
```

### 4. Provision a Server via Application API

```bash
curl -sS -X POST "https://panel.example.com/api/v1/application/servers" \
  -H "Authorization: Bearer ${SKYPORT_APP_KEY}" \
  -H "Accept: application/json" \
  -H "Content-Type: application/json" \
  -d '{
    "name": "eu-modded-01",
    "user_id": 7,
    "node_id": 2,
    "cargo_id": 4,
    "allocation_id": 15,
    "memory_mib": 4096,
    "disk_mib": 20480,
    "cpu_limit": 200
  }'
```
