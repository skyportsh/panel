# Skyport Panel

The panel is a [Laravel for Rust](https://laravel.com/rust/docs) application (`Cargo.toml` at the
repository root) with an Inertia v2 + React frontend in `resources/js`. Architecture,
conventions and the testing workflow are in [docs/architecture.md](docs/architecture.md).

## Working in this repository

- The `laravel-rust` crate bundles the Markdown docs for the exact framework version in use. Read
  them before using a framework API instead of guessing from Laravel PHP. Find them with
  `cargo metadata --format-version 1 | jq -r '.packages[] | select(.name == "laravel-rust") | .manifest_path'`
  (the `docs/` directory beside that `Cargo.toml`).
- Routes live in `src/routes/` and are listed in `src/routes/manifest.rs`. After changing a route,
  run `cargo run -- wayfinder:generate` and commit the generated TypeScript in `resources/js`.
  Inertia `<Form>` components use the generated `.form()` helpers, imported for the route's method.
- Migrations in `database/migrations/*.rs` keep the names existing databases have recorded in
  their `migrations` table. Never rename one.
- Every change ships with tests. Before pushing, run `cargo fmt --all --check`,
  `cargo clippy --all-targets -- -D warnings` and `cargo test`. CI also gates line coverage
  (90%) and the mutation score of changed code (75%); see `.github/workflows/rust.yml`.
- Frontend: `bun install --frozen-lockfile`, then `bun run build` (or `bun run dev`).
- Commits are atomic: stage a change together with everything it depends on, and run the checks
  above before pushing.

## Security invariants

- **Sessions and accounts.** Changing an email needs the current password; emails are stored
  lowercase. Signing out everywhere or changing a password revokes every session and remember
  token (`services::user_sessions`).
- **Impersonation.** Admins can never impersonate other admins. Starting or ending impersonation
  invalidates the session, including the password-confirmation timestamp, and the impersonator is
  re-verified on the way back, failing closed.
- **API keys.** Client keys start `skp_c_`, application keys `skp_a_`; only their SHA-256 hash is
  stored. A key's effective permissions are the intersection of its own and its owner's, and a key
  can never grant more than it holds (`services::api_keys`, `services::api_permission_registry`).
  Every endpoint stays documented in the OpenAPI catalog.
- **Nodes.** Node FQDNs are strictly validated, daemon URLs are only ever built by `daemon`, and
  daemon requests never follow redirects (no SSRF).
- **Daemon protocol.** `PROTOCOL_VERSION` (`config::skyport`) is an integer contract with skyportd,
  separate from the panel version in `Cargo.toml`.
- **Backups.** Quota counts `services::server_backups::QUOTA_STATUSES`; quota checks and state
  changes happen in one locked transaction, and an active backup can't be deleted.
- **Server databases.** Credentials are encrypted at rest, `database_limit` is checked under a
  lock, database hosts are validated against SSRF, and passwords are only shown with the
  `database.view_password` permission. Deleting a server drops its databases.
- **Ownership changes.** When a server changes owner, its interconnects are detached and pruned,
  its subusers revoked, and the daemon payload re-filtered, atomically.
- **Subusers.** Invites never reveal whether an email has an account; every action checks the
  subuser's granular permissions; subuser activity is visible to admins only.
- **SFTP login.** Rate-limited per email and per user ID, the limiter is hit before the password
  is checked, and emails match exactly.
- **Telemetry.** No secrets in telemetry auth, HTTPS only without following redirects, and log
  excerpts always pass through `console::telemetry::sanitizer`.
- **Themes and paths.** File-backed themes come from a strict allowlist, file paths are confined
  to their directory after resolving links, and theme CSS is sanitized (`services::app_settings`).
- **Deleting users and servers.** Goes through `services::user_deletion`: notify the daemon,
  release allocations and take locks in order before the cascading deletes.
- **WebAuthn.** The relying party ID and origins come from configuration, never from request
  headers; user verification (`UV`) is required; CBOR parsing has recursion and size caps and
  answers malformed input with 422.

## Universal Rules

- **CRITICAL**: NEVER add installation, update, backup, migration, or server management shell scripts to this repository. All install/update/migration scripts belong exclusively in `skyportsh/installer` (`install-panel.sh`, `update-panel.sh`, `migrate-panel.sh`).
