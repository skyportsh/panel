# The Rust port of the Skyport panel

The panel is being rewritten on [Laravel for Rust](https://crates.io/crates/laravel-rust) (`laravel-rust`
0.1.4, `inertia-laravel-rust` 0.1.1). The Rust app lives at the repository root next to the PHP
app, which stays as the reference implementation until every route is ported. Both share
`resources/js` (the React front end), the database and the `APP_KEY`.

This document is for whoever ports the next area. Read it top to bottom once, then use the
[route checklist](#route-checklist) to pick work.

- [Goals and compatibility promises](#goals-and-compatibility-promises)
- [Switching an install from PHP to Rust](#switching-an-install-from-php-to-rust)
- [Working on the port](#working-on-the-port)
- [Testing](#testing)
- [Module layout](#module-layout)
- [Conventions](#conventions)
- [Routes and Wayfinder](#routes-and-wayfinder)
- [Authentication](#authentication)
- [Console commands](#console-commands)
- [The PHP `.env`](#the-php-env)
- [Known gaps and differences](#known-gaps-and-differences)
- [Porting the remaining areas](#porting-the-remaining-areas)
- [Route checklist](#route-checklist)

## Goals and compatibility promises

- **Drop-in database.** The Rust migrations (`database/migrations/*.rs`) build exactly the
  schema the PHP migrations build, on SQLite, PostgreSQL and MySQL/MariaDB, and are recorded
  under the PHP file names, so an existing panel database counts as migrated. On SQLite, PHP
  builds a new database from its schema dump (`database/schema/sqlite-schema.sql`, from before
  the migrations were squashed), which differs from what the migrations build on MySQL and
  PostgreSQL in a few column types, defaults, `CHECK` constraints and indexes; on SQLite the Rust
  migrations build the dump's version, so a database migrated from scratch matches one built from
  the dump (`tests/schema_test.rs`). SQL Server, which Laravel supports, is not supported: the
  framework has no `sqlsrv` driver.
- **PHP-written values stay readable both ways.** `support::php_crypt` reads and writes Laravel's
  encrypter payloads (`encrypt`, `encryptString`, the `encrypted` casts, Fortify's two-factor
  columns), so either panel can read what the other wrote. `APP_PREVIOUS_KEYS` works as in PHP.
- **Password hashes.** PHP writes argon2id by default and also accepts bcrypt (`$2y$`) and
  argon2i. The Rust panel verifies all three (`support::hashing::verify_password`) and writes
  bcrypt, which PHP verifies too, so rolling back to PHP keeps every password working.
- **Same URLs, methods and props.** Every route keeps the PHP URI and methods, and every page
  receives the props the PHP controller sent, so `resources/js` works unchanged.

## Switching an install from PHP to Rust

1. Keep `.env` as it is: `APP_KEY`, `APP_PREVIOUS_KEYS`, `APP_URL` and the `DB_*` variables are read
   the same way (`DB_CONNECTION`, `DB_HOST`, `DB_PORT`, `DB_DATABASE`, `DB_USERNAME`,
   `DB_PASSWORD`, or `DB_URL`), and so are the mail, log and driver variables (see
   [the PHP `.env`](#the-php-env)). `tests/php_env_test.rs` boots the panel from `.env.example`
   so this keeps holding.
2. Build the front end (`npm run build`) and the panel (`cargo build --release`), then run
   `./target/release/skyport-panel migrate` (it finds nothing to run on an up-to-date database).
3. **Everyone signs in again.** PHP sessions and remember-me cookies are PHP serializations the
   Rust panel can't read. The session store marks its own rows (`rs1:`) and treats PHP rows as
   missing sessions, so old cookies simply lead to the login page. Password reset links mailed
   by PHP keep working; email verification links mailed by PHP don't (see
   [gaps](#known-gaps-and-differences)).
4. In production the panel only answers requests for the host in `APP_URL`, and trusts proxy
   headers only from `TRUSTED_PROXIES`.

## Working on the port

```sh
export PATH=~/.cargo/bin:$PATH                       # rust-toolchain.toml pins 1.100.1
CARGO_BUILD_JOBS=4 nice -n 10 cargo test             # every test; RUST_TEST_THREADS=4 is set in .cargo/config.toml
CARGO_BUILD_JOBS=4 nice -n 10 cargo run -q -- routes:parity      # the checklist below
CARGO_BUILD_JOBS=4 nice -n 10 cargo run -q -- wayfinder:generate # after adding a route to the manifest
~/.laravel/bin/laravel dev                           # the panel with Vite
```

Run one heavy command (cargo, `laravel dev`, Vite, npm) at a time; the machine is shared.

The framework's own documentation is in
`~/.cargo/registry/src/index.crates.io-*/laravel-rust-0.1.4/docs/*.md`, and the agent skills in
`.agents/skills` (written by `laravel new --rust`, kept on purpose) summarise it. Read the docs
before using an API; the source of the `laravel-rust-*-0.1.4` crates answers the rest.

## Testing

CI runs `.github/workflows/rust.yml`: format, clippy, build and `cargo test` on every push and pull
request that touches Rust; line coverage of at least 90%; on pull requests, mutation testing of
the changed lines with a score of at least 75%; and every Monday the full mutation run in 64
round-robin shards, combined and gated at 75% by `.github/scripts/mutants-gate.sh`. The mutation
score is (caught + timeout) / (caught + timeout + missed); unviable mutants (those that don't
build) don't count.

The tests need SQLite's command-line shell, `sqlite3` (Debian's `sqlite3` package), on `PATH`:
the framework loads `database/schema/sqlite-schema.sql` into each test database with it, and
without it every test that boots the application fails.

Locally, one heavy command at a time:

```sh
export PATH=~/.cargo/bin:$PATH
CARGO_BUILD_JOBS=4 nice -n 10 cargo fmt --all --check
CARGO_BUILD_JOBS=4 nice -n 10 cargo clippy --all-targets -- -D warnings

# Coverage, with the exclusions below
IGNORE='(^|/)src/main\.rs$|(^|/)src/services/database_provisioner/mysql\.rs$'
CARGO_BUILD_JOBS=4 nice -n 10 cargo llvm-cov --ignore-filename-regex "$IGNORE" --summary-only
CARGO_BUILD_JOBS=4 nice -n 10 cargo llvm-cov report --ignore-filename-regex "$IGNORE" --fail-under-lines 90

# Mutation testing (.cargo/mutants.toml sets the profile and timeouts). Always one job, and one
# file, diff or shard at a time: the whole crate is thousands of mutants of about 2-3 minutes each.
memory_pressure | tail -1; df -h /     # want at least 30% free memory and 10 GB free disk
CARGO_BUILD_JOBS=4 nice -n 10 cargo mutants --jobs 1 -f src/services/server_variables.rs
git diff main > /tmp/pr.diff && CARGO_BUILD_JOBS=4 nice -n 10 cargo mutants --jobs 1 --in-diff /tmp/pr.diff
CARGO_BUILD_JOBS=4 nice -n 10 cargo mutants --jobs 1 --sharding round-robin --shard 0/20
.github/scripts/mutants-gate.sh 75 mutants.out/outcomes.json
rm -rf mutants.out mutants.out.old     # and any leftover $TMPDIR/cargo-mutants-* directories
```

**Coverage exclusions** (`--ignore-filename-regex`), only for code tests can't run:

- `src/main.rs`: the binary's entry point boots the server and the console; `cargo test` never
  runs it. Everything it calls lives in the library and is tested there.
- `src/services/database_provisioner/mysql.rs`: connects to a database host and runs the
  statements. It needs a reachable MySQL server; the statements themselves are built and tested
  in `database_provisioner.rs`, and the handlers are tested with `FakeDatabaseProvisioner`.

**Mutation skips** are listed with their reasons in `.cargo/mutants.toml`: `src/main.rs`, the
test helpers in `src/testing.rs`, the generated route manifest, the development seeder and the
MySQL provisioner. A survivor that is a genuinely equivalent mutant gets an `exclude_re` entry
with a comment there; anything else gets a test.

## Module layout

```
src/
  app.rs                 Application builder: services, auth guard, routing, middleware stack
  config/                Config sections: database (PHP's DB_* variables), mail (MAIL_*), cors, skyport
                         (panel settings); php_env translates PHP's .env values before the framework reads them
  console/               Console commands and the schedule (see "Console commands")
  drivers/               Session and cache stores over the PHP panel's tables; smtp and sendmail mail transports
  http/
    handlers/            One module per PHP controller area: auth/*, settings/*, home
    middleware/          Ports of app/Http/Middleware, plus throttling and access guards
  models/                One model + factory per table, with PHP's casts, constants and helpers
  routes/
    web.rs, api.rs       Route registration, grouped like routes/*.php
    manifest.rs          Every PHP route (generated once from `php artisan route:list --json`)
    mod.rs               Route lookups by PHP name, `path(..)`, the area of each route
  services/              Ports of app/Services and the Fortify actions; no HTTP types in here
  support/               PHP compatibility (crypt, hashing, random), time formatting, Wayfinder generator
  testing.rs             Test application and shared test helpers
database/migrations/     Rust migrations named after the PHP ones
tests/*_test.rs          Feature tests (`#[laravel::test]`), ported from tests/Feature
```

PHP's `database/factories` and `database/seeders` and the rest of the PHP tree stay untouched.

## Conventions

**Handlers** live in `src/http/handlers/<area>/<controller>.rs`, one `pub async fn` per PHP
controller method with the same verb name (`index`, `show`, `store`, `update`, `destroy`).
Register them in `src/routes/web.rs` or `api.rs` with the PHP URI, inside the group whose
middleware matches the PHP route. A handler renders `inertia::render("<component>", props!{..})`
with the PHP component name and prop names (camelCase where PHP used camelCase). Put shared logic
in `services`, not in handlers.

Extractors: `Authenticated<User>` for the signed-in user, `Valid<T>` / `ValidRequest<T>` for
input, `Params<T>` for route parameters, `Query<T>` (`#[laravel::query]`) for query strings,
`Session`, `Auth<User>`. Put `Request` last, or use `ValidRequest<T>::request()` when a handler
needs both input and the request.

**Validation**: a `#[laravel::input]` struct per form with `#[validate(..)]` rules. Rules that
need the database (`unique(User::email, ignore = user)`) work as in PHP. For an error that isn't
a rule, return `Err(handlers::invalid("field", "message"))`: it redirects back with the error (or
answers 422 to JSON requests), like PHP's `ValidationException`. Name the error bag with
`InvalidInput::for_form("bag")` where PHP used `validateWithBag`.

**Authorization**: write a `#[policy]` per model in `src/policies/` (none exist yet) and call
`user.authorize(ServerPolicy::update, &server).await?`. Where PHP authorizes a form request,
use `#[validate(authorize(Policy::ability, route("server")))]` on the input type: it runs
**before** validation, which is the fix from a82aaa2 (client/API keys must authorize before
validating). Admin-only routes go in a group with `ensure_admin`; routes that need a recent
password confirmation use `require_password_confirmation`.

**Errors**: `laravel::abort!(404, "..")` or `return Err(laravel::abort(403))`. Inertia requests get
the `errors/error` page with `error: {status, message}` (see
`HandleInertiaRequests::error_page`).

**Mutation audit**: `record_user_activity` records every non-GET named route into
`user_activities` using `action_for(route_name)`, the PHP table of action names. A handler adds
details or overrides the action with `AuditContext::put(..)`. Add an entry to `action_for` when you
port a mutating route whose PHP action name isn't there.

**Rate limits**: use `throttle_client(ClientLimiter::..)` for the PHP panel's named limiters and
`Throttle::per_minute(n).bucket("name")` for inline `throttle:n,1`.

**The daemon (skyportd) HTTP client** goes in `src/daemon/`: a `DaemonClient` built from a `Node`
(base URL `scheme://fqdn:daemon_port`, `use_ssl` picking https/wss, the node credential as bearer
token) with one method per daemon endpoint, mirroring the PHP services that call `Http::`
(`ServerPowerService`, `ServerFilesystemService`, ...). Use `laravel::http::client` so tests can
fake it. Services call the client; handlers never call it directly.

**Models**: `src/models/<model>.rs` mirrors `app/Models`: columns as fields, PHP constants as
associated consts, PHP helper methods as methods. Encrypted columns stay `String` and go through
`support::php_crypt`.

**Tests** go in `tests/<area>_test.rs`, one `#[laravel::test]` per PHP test, named after it.
Each test gets a migrated SQLite database that's rolled back afterwards. Helpers in
`app::testing`:

- `user()` / `admin()`: a verified user or admin with the password `password`; factories for every
  model (`Server::factory().state(..).create()`), including `User::factory().unverified()`,
  `.suspended()`, `.with_two_factor()` (TOTP secret `JBSWY3DPEHPK3PXP`, recovery code
  `recovery-code-1`).
- `set_password_hash(&user, hash)`: store a PHP-made hash as-is.
- `fake_daemon()` + `daemon_url(&node, "/api/servers/*")`: fake skyportd; requests no pattern
  matches fail.
- Requests: `app.get(..).acting_as(&user)`, `.with_session(json!({..}))`, `.from("/page")`,
  `.form([..])`, `.json(..)`; assertions such as `assert_inertia().component(..).equals(..)`,
  `assert_redirect_back_with_errors(&[..])`, `assert_invalid_in("bag", &[..])`.
- `mail::fake()` for mail; `laravel::http::client::fake()` for other outgoing HTTP.
- To use a different driver for one test, write a factory like
  `fn with_database_sessions() -> Application` in the test file and name it in
  `#[laravel::test(app = with_database_sessions)]`.
- `#[laravel::test(app = app::testing::unpinned)]` (or a factory over `configure_unpinned()`) runs
  a test on a SQLite file of its own, connected as in production: a pool of 8 connections, no test
  transaction, a 2-second busy timeout. A query beside a transaction opened with `db::begin`
  instead of through `tx` / `tx.scope` takes another connection and fails with "the SQLite
  database is locked", as in production. (The pinned default catches that too, as "couldn't
  acquire a connection", but hides anything that depends on several connections or on commits.)
  `tests/unpinned_transactions_test.rs` uses it with the database session and cache stores.
  `SKYPORT_TEST_DATABASE=unpinned cargo test` runs the whole suite this way, except tests built
  on `configure_pinned()`, which need `refresh_database`. The databases are copies of a template
  migrated once per test process, in `storage/app/unpinned/`.

The targets are 90% line coverage and a 75% mutation score, so port the PHP tests along with each
route, and add tests for branches PHP left untested.

## Routes and Wayfinder

Wayfinder generated TypeScript route helpers from PHP's route list at build time. The Rust panel
replaces it with a committed route manifest and a generator, and keeps `resources/js` unchanged:

- `src/routes/manifest.rs` lists all 302 PHP routes (`RouteSpec { area, name, methods, uri, action,
  bound }`). It's the source of truth for URIs and names while PHP and Rust coexist.
- `wayfinder:generate` (`src/support/wayfinder.rs`) writes `resources/js/routes/**` and
  `resources/js/actions/**` from the manifest with the same module paths and export names
  Wayfinder used. Each export is a `defineRoute(..)` call into a small runtime appended to
  `resources/js/wayfinder/index.ts`, which provides `.url()`, `.get()`, `.form()`, and the rest
  with the same argument handling as Wayfinder. The generated files are committed and the Vite
  plugin is removed; a test fails when they're stale.
- `routes:parity` compares the manifest with the routes the Rust app registers, and prints the
  checklist below. `tests/home_test.rs` fails when the checklist in this file is stale and when the
  app registers a route that isn't in the manifest.
- In Rust, link to ported routes with `route!(handler, ..)` / `redirect!(handler)`; for a route
  that may not be ported yet, `routes::path("client.servers.files", &[&id])`.

A new route (one PHP doesn't have yet) is added to `manifest.rs` by hand, then
`wayfinder:generate` is run.

## Authentication

The Rust panel reimplements Fortify plus the panel's customisations:

| Feature | Where |
| --- | --- |
| Login (5/min per email+IP), logout, `/` redirect | `handlers/auth/login.rs`, `routes/web.rs` |
| Registration (sends a verification link) | `handlers/auth/register.rs` |
| Password reset links in `password_reset_tokens`, compatible with PHP's | `services/password_resets.rs` |
| Reset revokes passkeys, sessions, remember tokens and cached API keys (5b47bbb) | `password_resets::complete_reset` |
| Email verification (signed links, then linking pending server invitations) | `handlers/auth/verification.rs` |
| Password confirmation (`AUTH_PASSWORD_TIMEOUT`, 423 for JSON) | `handlers/auth/confirm_password.rs`, `middleware/access.rs` |
| TOTP 2FA + recovery codes in Fortify's encrypted columns, replay protection | `services/two_factor.rs`, `handlers/auth/two_factor.rs` |
| Suspended users are signed out | `middleware/suspended.rs` |
| Password/email change revokes other sessions and remember tokens | `services/user_sessions.rs` |
| Account deletion revokes reset tokens (24bd395) | `services/user_deletion.rs` |
| CSP with a per-request nonce (22fcd65) and the other security headers | `middleware/headers.rs` |
| Passkeys (WebAuthn): ES256/RS256 registration and sign-in, revoked on password reset | `services/passkeys.rs`, `handlers/auth/passkeys.rs`, `handlers/settings/passkeys.rs` |

## Console commands

PHP's Artisan commands are subcommands of the panel binary (`./target/release/skyport-panel
<command>`, or `cargo run -q -- <command>` while developing; `skyport-panel list` shows them all).
They live in `src/console/` and are tested in `tests/console_test.rs` and `tests/telemetry_test.rs`.

| Command | PHP | Notes |
| --- | --- | --- |
| `user:create [--name=] [--email=] [--password=] [--admin]` | `CreateUser` | Asks for what's missing. The password is asked for with hidden input; `--password` still works for automation but warns that it lands in shell history and the process list (71f4ff2). Without `--admin` it asks whether the user is an administrator (no, with `--no-interaction`). Same rules as PHP (name, unique email, password of 8+ characters); the user is created verified and pending server invitations to the email are linked. |
| `environment:setup [--url=] [--db-connection=sqlite] [--db-host= --db-port= --db-database= --db-username= --db-password=] [--cache= --queue= --session=]` | `EnvironmentSetup` | Writes the production values into `.env` (from `.env.example` when missing); the `DB_*` options are written only for `mysql`, as in PHP. Hardened like eae7d8b: a value with a line break or NUL byte is refused before anything is written, other values are quoted and escaped, and the file is made `0600`. |
| `telemetry:report [--event=heartbeat\|install] [--dry-run]` | `TelemetryReport`, `TelemetryService` | See below. |
| `routes:parity`, `wayfinder:generate` | - | Port tooling (see [Routes and Wayfinder](#routes-and-wayfinder)). |

**A fresh install creates its first admin with `skyport-panel user:create`** (after `migrate`):

```sh
./target/release/skyport-panel migrate --force
./target/release/skyport-panel user:create --name="Admin" --email=admin@example.com --admin
```

**Telemetry** (`src/console/telemetry/`) honours the same opt-outs as PHP:
`SKYPORT_TELEMETRY_ENABLED` wins when set, otherwise the admin setting (on by default) decides;
`SKYPORT_TELEMETRY_ENDPOINT` must be HTTPS (plain HTTP only on a loopback host) without
credentials, query or fragment. Reports are anonymous (a SHA-256 of `APP_KEY` as instance ID, hashed
node IDs, counts and driver names, no names, hosts, addresses or emails), errors are sanitised
by a port of PHP's `sanitizeErrorMessage` (checked against PHP's own output in
`tests/fixtures/telemetry/sanitizer.json`), requests don't follow redirects and are retried once
after a connection failure or a 5xx only. `--dry-run` prints the payload without sending. Tests
fake the HTTP client and refuse stray requests. Differences from PHP: `php_version` is sent as
`null`, and the recent errors come from the newest `storage/logs/laravel*.log`, which is either
PHP's Monolog file or the Rust panel's `daily` channel (text or JSON lines; Rust writes log files
when `LOG_CHANNEL` includes `daily`, `single` or a `stack` of them, as PHP's default does).

**Schedule**: `src/console/mod.rs` schedules `telemetry:report --event=heartbeat` daily, without
overlapping (PHP's `routes/console.php`). As with PHP, run the scheduler from cron every minute:

```cron
* * * * * cd /path/to/panel && ./target/release/skyport-panel schedule:run >> /dev/null 2>&1
```

`without_overlapping` needs a cache store shared between processes (`CACHE_STORE=database`, as
`environment:setup` writes).

`environment:setup` copies `.env.example` unchanged; the panel reads its PHP values as described
in [the PHP `.env`](#the-php-env).

## The PHP `.env`

The framework names some drivers differently from PHP and has no SMTP transport. `app::configure`
reads the environment (`app::configure_with_env` takes one, for tests), translates PHP's values
before the framework reads them (`config::php_env`), and logs one line at startup saying what it
translated (`Translated the PHP panel's .env: LOG_CHANNEL=stack (LOG_STACK=single) is daily`).
A value that is neither PHP's nor the framework's stops the panel at startup with the supported
values. A variable set to `null` reads as unset, in both panels.

**Mail** (`config::mail`, transports in `drivers::mail`). `MAIL_MAILER` is one of:

| Value | Sends with |
| --- | --- |
| `smtp` | SMTP (lettre over rustls, the system's certificates). `MAIL_URL` (`smtp://` or `smtps://`, with Symfony's `auto_tls`, `require_tls`, `verify_peer` and `local_domain` options) wins over `MAIL_SCHEME`, `MAIL_HOST` (`127.0.0.1`), `MAIL_PORT` (`2525`), `MAIL_USERNAME`, `MAIL_PASSWORD` and `MAIL_EHLO_DOMAIN` (default: `APP_URL`'s host). `MAIL_SCHEME=smtps` or port 465 is TLS from the first byte; otherwise STARTTLS when the server offers it, as PHP does. Laravel 10's `MAIL_ENCRYPTION` is read when `MAIL_SCHEME` isn't set (`ssl` is `smtps`, `tls` is `smtp`). The panel authenticates only when a username is set. Connecting and each reply time out after 30 seconds. |
| `sendmail` | The program in `MAIL_SENDMAIL_PATH` (`/usr/sbin/sendmail -bs -i`), run as `<program> -i -f <from> -- <recipients>` with the message on standard input: the other arguments, including `-bs`, are ignored. |
| `log`, `array` | Nothing: the mail is written to the log. |
| `ses`, `ses-v2` | Amazon SES (the framework's `ses` transport). |
| `resend` | Resend (`RESEND_API_KEY`). |
| `failover` | `smtp`, then `log`, as in PHP's `config/mail.php`. |

PHP's `mailgun`, `postmark` and `roundrobin` aren't supported. `MAIL_FROM_ADDRESS` and
`MAIL_FROM_NAME` are read as in PHP.

**Logs**. `LOG_CHANNEL` takes PHP's and the framework's channel names, comma-separated:

| PHP channel | Rust channel |
| --- | --- |
| `stack` | The channels in `LOG_STACK` (default `single`), each translated |
| `single`, `daily`, `emergency` | `daily`: `storage/logs/laravel.<date>.log`, `LOG_DAILY_DAYS` days (14) |
| `stderr`, `errorlog`, `syslog` | `stderr` |
| `null` | none |
| `slack`, `papertrail` | left out, with a warning at startup |

So the PHP default (`stack` of `single`) keeps writing to `storage/logs`, where `telemetry:report`
finds recent errors. `LOG_LEVEL` takes PHP's levels (`notice`, `warning`, `critical`, `alert`,
`emergency` map to the nearest); `RUST_LOG` wins over it. `LOG_DEPRECATIONS_CHANNEL` is ignored:
the Rust panel logs no PHP deprecations. An unset `LOG_CHANNEL` means `stderr` (PHP: `stack`).

**Drivers**. `CACHE_STORE=array` is `memory` and `file` is `database` (no file store);
`SESSION_DRIVER=array` is `memory`; `QUEUE_CONNECTION=deferred` or `background` is `sync`;
`BROADCAST_CONNECTION=log` and `null` work as in PHP. `REDIS_HOST`, `REDIS_PORT`, `REDIS_USERNAME`
and `REDIS_PASSWORD` become `REDIS_URL` when it isn't set. Unset, `CACHE_STORE` and
`SESSION_DRIVER` take the framework's defaults (`memory`, `cookie`) rather than PHP's
(`database`); `.env.example` and `environment:setup` always set them.

**Not read by the Rust panel** (harmless, left in `.env`): `APP_LOCALE`, `APP_FALLBACK_LOCALE`,
`APP_FAKER_LOCALE`, `APP_MAINTENANCE_DRIVER`, `PHP_CLI_SERVER_WORKERS`, `HASH_DRIVER` and
`ARGON_*` (the panel writes bcrypt and verifies PHP's hashes, see
[goals](#goals-and-compatibility-promises)), `MEMCACHED_HOST`, `REDIS_CLIENT`,
`LOG_DEPRECATIONS_CHANNEL` and `VITE_APP_NAME` (used by `npm run build`).

## Known gaps and differences

Framework limitations and deliberate differences, with the workaround in place:

- **SQL Server** isn't supported (no framework driver).
- **MySQL/MariaDB `timestamp` vs `datetime`**: the framework's timestamp columns are `datetime`
  on MySQL where Laravel's are `timestamp`. Values read and write the same; only the column type
  differs. PostgreSQL and SQLite match exactly. To compare a database, run
  `tests/fixtures/schema/<driver>_schema.sql` against it and diff the output with
  `tests/fixtures/schema/<driver>.txt` (snapshots of a PHP-migrated database).
- **Argon2 hashes**: the framework's `attempt` and `current_password` rule only know bcrypt, so
  login, password confirmation, password change, email change and account deletion check
  passwords with `support::hashing::verify_password`. Don't use `current_password` or
  `auth.attempt` in new code.
- **Uncompromised passwords**: PHP's `Password::defaults()` also checks Have I Been Pwned in
  production; the framework's `PasswordRule` has no such check.
- **Email verification links** are signed by the framework differently from PHP, so links PHP
  mailed before the switch are rejected (403); the user can request a new one.
- **Throttle buckets**: PHP's `throttle:6,1` shares one bucket per user between the profile,
  password and verification routes; Rust uses one bucket per group (`profile`, `verification`,
  `sessions`).
- **405 responses** come from the router before any middleware, so they're the framework's plain
  405 page instead of the Inertia error page PHP renders.
- **Hosts**: in production Rust only answers for the `APP_URL` host.
- **Impersonation**: signing out the current device while impersonating only invalidates the
  session (the impersonation routes themselves are area A).
- **Unconfirmed 2FA**: Fortify's `ensureStateIsValid` (dropping an unconfirmed secret when the
  security page is left) isn't ported; an unconfirmed secret simply stays until confirmed,
  disabled or replaced.
- **Framework routes**: `/broadcasting/auth` and `/_workflow/resume` are registered by the
  framework and aren't PHP routes.
- **`/storage/{path}` (GET and PUT)** is not applicable: the framework serves local storage through
  its own disk mount (`/storage/private/local`, with signed URLs), and the PHP panel never issues
  temporary URLs, so the checklist marks both routes `n/a`.

## Porting the remaining areas

The checklist groups the remaining routes into three areas that can be ported in parallel:

- **(A) Admin**: users (incl. impersonation), nodes and allocations, locations, cargo, database
  hosts, servers, API keys, settings and themes. Needs `ensure_admin` and the daemon client for
  node and server operations.
- **(B) Client server pages**: console, files, databases, backups, allocations, firewall,
  interconnect, users (subusers), workflows, settings and transfers. Every page checks
  `ServerUser` permissions (`ServerUser::has_permission`, `expanded_permissions`); the shared props
  `serverAccess`, `serverSwitcher` and `serverTransfer` are already provided by
  `HandleInertiaRequests`. Transfers follow ce91af7: protocol version 3
  (`config::skyport::PROTOCOL_VERSION`) and the transfer lock (`Server::transfer_lock_state`).
  PHP's `ServerNotFound` redirect for deleted servers belongs here too.
- **(C) Daemon API, public/client API and API docs**: the routes skyportd calls (heartbeats,
  configuration, SFTP auth, transfer callbacks), the client and application API authenticated by
  API keys, and the API docs pages. The daemon API, `/api/v1` authentication
  (`AuthenticateApiKey`, `RequireApiPermission`, `api_security_headers` in
  `http/middleware/api.rs`; `services::{api_keys, api_key_authentication, api_permission_registry}`),
  the docs and the account endpoints are ported. A `/api/v1` handler takes `ApiAuth` (the effective
  key and its owner) and answers with `handlers::api::resource`; error responses are rewritten to
  the API's error body by `api_security_headers`. Lists go through `handlers::api::support`
  (`paginate_query` + `collection_response`, `error_response`, `empty_response`); server endpoints
  authorize with `handlers::api::server_access` and key management with
  `handlers::api::key_delegation` before validating (`handlers::api::requests` holds the API key
  forms); `record_api_activity` logs writes on the `/client` and `/application` groups. Server
  resources (`ClientServerResource`, `AllocationResource`) are in `handlers::api::server_resources`;
  the power, websocket and filesystem logic is shared with area B (`services::server_power`,
  `daemon::files`, `support::{server_power_state, cargo_runtime_image}`), and form
  requests' `authorize()` is `client_servers::may` (403 "This action is unauthorized."). The OpenAPI document, its endpoint catalog and the
  permission groups are JSON dumped from the PHP services (`services/openapi_specification/dump.php`).
  The server child resources (`BackupResource`, `ServerDatabaseResource`, `DatabaseHostResource`,
  `FirewallRuleResource`, `InterconnectResource`, `ServerUserResource`, `WorkflowResource`) are in
  `handlers::api::resources`; a form request's `authorize()` before validation is
  `server_access::{authorize_form_permission, authorize_form_owner_or_admin}`. Firewall rules and
  workflows have no PHP service, so their logic is in `services::{server_firewall, server_workflows}`.
  An `abort(422, ..)` renders as PHP's `HttpException` error, not as an empty validation error.
  The Application API handlers are `handlers::api::application_*`; their form requests are
  `#[validate(anyone)]` / hand-written `ValidatesRequest` copies of the admin ones (the admin
  structs authorize a session user, which API requests don't have). `LocationResource`,
  `NodeResource` (`NodeExtras`), `UserResource` extras (`UserExtras`) and an allocation resource
  that reads the loaded `server` relation are in `handlers::api::resources`; node allocations go
  through `services::node_allocation` (PHP's `NodeAllocationService`). Read settings back with
  `AppSettings::load()` after changing them: `app_settings::current()` is cached per request.
  Cargo, depot, servers and database hosts reuse the admin services (`cargo_definitions`, `depot`,
  `server_management`, `server_allocations`, `server_power`, `server_transfer`, the admin
  `cargo::ensure_unique` and `database_hosts::delete_unused`); their resources are
  `cargo_attributes`, `application_server_attributes` (`ServerExtras`) and
  `application_database_host_attributes` in `handlers::api::resources`. Unlike PHP, the cargo-dependent
  `docker_image` and `variables` rules of the server forms run after the other rules pass, and
  allocations embedded in a server list or `show` have null timestamps (PHP loads them with only
  their own columns). The admin transfer form posts to `handlers::admin::server_transfers`.

Shared services after merging the areas (reuse these, don't add parallel ones):

- `services::api_keys` issues, updates and deletes keys for the API and both web pages;
  `services::api_key_management` only holds the web forms' checks and input parsing.
  `services::api_permission_registry` is the one permission registry (its groups serialize to the
  pages' `permissionGroups` prop), and `handlers::api::api_key_attributes` is `ApiKeyResource`.
- `services::server_access` is the user half of server authorization (owner, admin, subuser
  permission); `handlers::api::server_access` adds the API key's scope and permissions on top.
- `services::server_configuration` (`payload`, `allocations_for`, `node_online`) and
  `services::node_configuration` (`issue`, `enroll`, `credential_for_secret`,
  `configuration_payload`) serve the daemon API, the admin area and transfers.
- Daemon calls: `daemon::server` (`push`, `power`), `daemon::admin` (deletion, node configuration
  pushes, reinstall, install log), `daemon::backups`, `daemon::files`; `daemon::api` holds only
  the transfer actions. `ServerUser::available_permissions()` lists the subuser permissions.

Start each area by adding its daemon client calls, policies and services, then the handlers with
their tests, then regenerate this checklist.

## Route checklist

Generated by `cargo run -q -- routes:parity`; `tests/home_test.rs` checks it's current.

### Foundation: auth, settings and shell (45/45 done)

| Status | Method | URI | Name | PHP action |
|---|---|---|---|---|
| done | GET | `/` | - | `Closure` |
| done | POST | `/email/verification-notification` | verification.send | `EmailVerificationNotificationController@store` |
| done | GET | `/email/verify` | verification.notice | `EmailVerificationPromptController@__invoke` |
| done | GET | `/email/verify/{id}/{hash}` | verification.verify | `VerifyEmailController@__invoke` |
| done | GET | `/forgot-password` | password.request | `PasswordResetLinkController@create` |
| done | POST | `/forgot-password` | password.email | `PasswordResetLinkController@store` |
| done | GET | `/login` | login | `AuthenticatedSessionController@create` |
| done | POST | `/login` | login.store | `AuthenticatedSessionController@store` |
| done | POST | `/login/passkeys` | passkeys.authentication.store | `PasskeyAuthenticationController@store` |
| done | GET | `/login/passkeys/options` | passkeys.authentication.create | `PasskeyAuthenticationController@create` |
| done | POST | `/logout` | logout | `AuthenticatedSessionController@destroy` |
| done | GET | `/register` | register | `RegisteredUserController@create` |
| done | POST | `/register` | register.store | `RegisteredUserController@store` |
| done | POST | `/reset-password` | password.update | `NewPasswordController@store` |
| done | GET | `/reset-password/{token}` | password.reset | `NewPasswordController@create` |
| done | GET\|POST\|PUT\|PATCH\|DELETE\|OPTIONS | `/settings` | - | `RedirectController` |
| done | GET | `/settings/activity` | activity.edit | `ActivityController@edit` |
| done | GET | `/settings/api-keys` | api-keys.index | `ApiKeysController@index` |
| done | POST | `/settings/api-keys` | api-keys.store | `ApiKeysController@store` |
| done | DELETE | `/settings/api-keys/{apiKey}` | api-keys.destroy | `ApiKeysController@destroy` |
| done | PATCH | `/settings/api-keys/{apiKey}` | api-keys.update | `ApiKeysController@update` |
| done | POST | `/settings/passkeys` | passkeys.store | `PasskeyController@store` |
| done | GET | `/settings/passkeys/options` | passkeys.create | `PasskeyController@create` |
| done | DELETE | `/settings/passkeys/{passkey}` | passkeys.destroy | `PasskeyController@destroy` |
| done | PUT | `/settings/password` | user-password.update | `SecurityController@update` |
| done | GET | `/settings/preferences` | preferences.edit | `Controller` |
| done | DELETE | `/settings/profile` | profile.destroy | `ProfileController@destroy` |
| done | GET | `/settings/profile` | profile.edit | `ProfileController@edit` |
| done | PATCH | `/settings/profile` | profile.update | `ProfileController@update` |
| done | GET | `/settings/security` | security.edit | `SecurityController@edit` |
| done | DELETE | `/settings/sessions` | sessions.destroy-others | `SessionsController@destroyOthers` |
| done | GET | `/settings/sessions` | sessions.edit | `SessionsController@edit` |
| done | DELETE | `/settings/sessions/{session}` | sessions.destroy | `SessionsController@destroy` |
| done | GET | `/two-factor-challenge` | two-factor.login | `TwoFactorAuthenticatedSessionController@create` |
| done | POST | `/two-factor-challenge` | two-factor.login.store | `TwoFactorAuthenticatedSessionController@store` |
| done | GET | `/user/confirm-password` | password.confirm | `ConfirmablePasswordController@show` |
| done | POST | `/user/confirm-password` | password.confirm.store | `ConfirmablePasswordController@store` |
| done | GET | `/user/confirmed-password-status` | password.confirmation | `ConfirmedPasswordStatusController@show` |
| done | POST | `/user/confirmed-two-factor-authentication` | two-factor.confirm | `ConfirmedTwoFactorAuthenticationController@store` |
| done | DELETE | `/user/two-factor-authentication` | two-factor.disable | `TwoFactorAuthenticationController@destroy` |
| done | POST | `/user/two-factor-authentication` | two-factor.enable | `TwoFactorAuthenticationController@store` |
| done | GET | `/user/two-factor-qr-code` | two-factor.qr-code | `TwoFactorQrCodeController@show` |
| done | GET | `/user/two-factor-recovery-codes` | two-factor.recovery-codes | `RecoveryCodeController@index` |
| done | POST | `/user/two-factor-recovery-codes` | two-factor.regenerate-recovery-codes | `RecoveryCodeController@store` |
| done | GET | `/user/two-factor-secret-key` | two-factor.secret-key | `TwoFactorSecretKeyController@show` |

### (A) Admin (60/60 done)

| Status | Method | URI | Name | PHP action |
|---|---|---|---|---|
| done | GET | `/admin` | admin.dashboard | `DashboardController@index` |
| done | GET | `/admin/activity` | admin.activity.index | `AuditLogController@index` |
| done | GET | `/admin/api-keys` | admin.api-keys.index | `ApiKeysController@index` |
| done | POST | `/admin/api-keys` | admin.api-keys.store | `ApiKeysController@store` |
| done | DELETE | `/admin/api-keys/bulk-destroy` | admin.api-keys.bulk-destroy | `ApiKeysController@bulkDestroy` |
| done | DELETE | `/admin/api-keys/{apiKey}` | admin.api-keys.destroy | `ApiKeysController@destroy` |
| done | PATCH | `/admin/api-keys/{apiKey}` | admin.api-keys.update | `ApiKeysController@update` |
| done | GET | `/admin/cargo` | admin.cargo.index | `CargoController@index` |
| done | POST | `/admin/cargo` | admin.cargo.store | `CargoController@store` |
| done | DELETE | `/admin/cargo/bulk-destroy` | admin.cargo.bulk-destroy | `CargoController@bulkDestroy` |
| done | POST | `/admin/cargo/import` | admin.cargo.import | `CargoController@importCargo` |
| done | DELETE | `/admin/cargo/{cargo}` | admin.cargo.destroy | `CargoController@destroy` |
| done | PATCH | `/admin/cargo/{cargo}` | admin.cargo.update | `CargoController@update` |
| done | GET | `/admin/databases` | admin.databases.index | `DatabaseHostsController@index` |
| done | POST | `/admin/databases` | admin.databases.store | `DatabaseHostsController@store` |
| done | DELETE | `/admin/databases/bulk-destroy` | admin.databases.bulk-destroy | `DatabaseHostsController@bulkDestroy` |
| done | DELETE | `/admin/databases/{databaseHost}` | admin.databases.destroy | `DatabaseHostsController@destroy` |
| done | PATCH | `/admin/databases/{databaseHost}` | admin.databases.update | `DatabaseHostsController@update` |
| done | POST | `/admin/databases/{databaseHost}/test` | admin.databases.test | `DatabaseHostsController@testConnection` |
| done | DELETE | `/admin/depot/{key}` | admin.depot.destroy | `DepotController@destroy` |
| done | POST | `/admin/depot/{key}/install` | admin.depot.install | `DepotController@install` |
| done | GET | `/admin/locations` | admin.locations.index | `LocationsController@index` |
| done | POST | `/admin/locations` | admin.locations.store | `LocationsController@store` |
| done | DELETE | `/admin/locations/bulk-destroy` | admin.locations.bulk-destroy | `LocationsController@bulkDestroy` |
| done | DELETE | `/admin/locations/{location}` | admin.locations.destroy | `LocationsController@destroy` |
| done | PATCH | `/admin/locations/{location}` | admin.locations.update | `LocationsController@update` |
| done | GET | `/admin/nodes` | admin.nodes.index | `NodesController@index` |
| done | POST | `/admin/nodes` | admin.nodes.store | `NodesController@store` |
| done | DELETE | `/admin/nodes/bulk-destroy` | admin.nodes.bulk-destroy | `NodesController@bulkDestroy` |
| done | DELETE | `/admin/nodes/{node}` | admin.nodes.destroy | `NodesController@destroy` |
| done | PATCH | `/admin/nodes/{node}` | admin.nodes.update | `NodesController@update` |
| done | POST | `/admin/nodes/{node}/allocations` | admin.nodes.allocations.store | `NodesController@storeAllocation` |
| done | DELETE | `/admin/nodes/{node}/allocations/bulk-destroy` | admin.nodes.allocations.bulk-destroy | `NodesController@bulkDestroyAllocations` |
| done | DELETE | `/admin/nodes/{node}/allocations/{allocation}` | admin.nodes.allocations.destroy | `NodesController@destroyAllocation` |
| done | POST | `/admin/nodes/{node}/configure-token` | admin.nodes.configure-token | `NodesController@generateConfigurationToken` |
| done | GET | `/admin/servers` | admin.servers.index | `ServersController@index` |
| done | POST | `/admin/servers` | admin.servers.store | `ServersController@store` |
| done | DELETE | `/admin/servers/bulk-destroy` | admin.servers.bulk-destroy | `ServersController@bulkDestroy` |
| done | DELETE | `/admin/servers/{server}` | admin.servers.destroy | `ServersController@destroy` |
| done | PATCH | `/admin/servers/{server}` | admin.servers.update | `ServersController@update` |
| done | POST | `/admin/servers/{server}/allocations` | admin.servers.allocations.store | `ServersController@storeAllocation` |
| done | PATCH | `/admin/servers/{server}/allocations/primary` | admin.servers.allocations.primary.update | `ServersController@updatePrimaryAllocation` |
| done | DELETE | `/admin/servers/{server}/allocations/{allocation}` | admin.servers.allocations.destroy | `ServersController@destroyAllocation` |
| done | GET | `/admin/servers/{server}/install-log` | admin.servers.install-log | `ServersController@downloadInstallLog` |
| done | POST | `/admin/servers/{server}/reinstall` | admin.servers.reinstall | `ServersController@reinstall` |
| done | PATCH | `/admin/servers/{server}/startup` | admin.servers.update-startup | `ServersController@updateStartup` |
| done | GET | `/admin/servers/{server}/transfer` | admin.servers.transfer.show | `ServersController@showTransfer` |
| done | POST | `/admin/servers/{server}/transfer` | admin.servers.transfer | `ServersController@transfer` |
| done | POST | `/admin/servers/{server}/transfer/cancel` | admin.servers.transfer.cancel | `ServersController@cancelTransfer` |
| done | GET | `/admin/settings` | admin.settings.index | `SettingsController@index` |
| done | PATCH | `/admin/settings` | admin.settings.update | `SettingsController@update` |
| done | POST | `/admin/stop-impersonating` | admin.stop-impersonating | `UsersController@stopImpersonating` |
| done | GET | `/admin/users` | admin.users.index | `UsersController@index` |
| done | POST | `/admin/users` | admin.users.store | `UsersController@store` |
| done | DELETE | `/admin/users/bulk-destroy` | admin.users.bulk-destroy | `UsersController@bulkDestroy` |
| done | DELETE | `/admin/users/{user}` | admin.users.destroy | `UsersController@destroy` |
| done | PATCH | `/admin/users/{user}` | admin.users.update | `UsersController@update` |
| done | POST | `/admin/users/{user}/impersonate` | admin.users.impersonate | `UsersController@impersonate` |
| done | POST | `/admin/users/{user}/suspend` | admin.users.suspend | `UsersController@suspend` |
| done | POST | `/admin/users/{user}/unsuspend` | admin.users.unsuspend | `UsersController@unsuspend` |

### (B) Client server pages (52/52 done)

| Status | Method | URI | Name | PHP action |
|---|---|---|---|---|
| done | DELETE | `/api/client/servers/{server}/files` | client.servers.files.destroy | `ServerFilesController@destroy` |
| done | POST | `/api/client/servers/{server}/files` | client.servers.files.store | `ServerFilesController@storeFile` |
| done | POST | `/api/client/servers/{server}/files/archive` | client.servers.files.archive | `ServerFilesController@archive` |
| done | GET | `/api/client/servers/{server}/files/contents` | client.servers.files.contents | `ServerFilesController@contents` |
| done | PUT | `/api/client/servers/{server}/files/contents` | client.servers.files.contents.update | `ServerFilesController@updateContents` |
| done | POST | `/api/client/servers/{server}/files/copy` | client.servers.files.copy | `ServerFilesController@copy` |
| done | POST | `/api/client/servers/{server}/files/directories` | client.servers.files.directories.store | `ServerFilesController@storeDirectory` |
| done | POST | `/api/client/servers/{server}/files/extract` | client.servers.files.extract | `ServerFilesController@extract` |
| done | POST | `/api/client/servers/{server}/files/move` | client.servers.files.move | `ServerFilesController@move` |
| done | PATCH | `/api/client/servers/{server}/files/permissions` | client.servers.files.permissions.update | `ServerFilesController@updatePermissions` |
| done | PATCH | `/api/client/servers/{server}/files/rename` | client.servers.files.rename | `ServerFilesController@rename` |
| done | POST | `/api/client/servers/{server}/files/upload` | client.servers.files.upload | `ServerFilesController@upload` |
| done | POST | `/api/client/servers/{server}/power` | client.servers.power | `ServerPowerController@store` |
| done | GET | `/api/client/servers/{server}/transfer` | client.servers.transfer | `ServerTransferStatusController` |
| done | GET | `/api/client/servers/{server}/websocket` | client.servers.websocket | `ServerWebsocketController@show` |
| done | GET | `/home` | home | `HomeController@index` |
| done | GET | `/server/{server}/backups` | client.servers.backups | `ServerBackupsController@index` |
| done | POST | `/server/{server}/backups` | client.servers.backups.store | `ServerBackupsController@store` |
| done | DELETE | `/server/{server}/backups/{backup}` | client.servers.backups.destroy | `ServerBackupsController@destroy` |
| done | GET | `/server/{server}/backups/{backup}/download` | client.servers.backups.download | `ServerBackupsController@download` |
| done | POST | `/server/{server}/backups/{backup}/restore` | client.servers.backups.restore | `ServerBackupsController@restore` |
| done | GET | `/server/{server}/console` | client.servers.console | `ServerConsoleController@show` |
| done | GET | `/server/{server}/databases` | client.servers.databases | `ServerDatabasesController@index` |
| done | POST | `/server/{server}/databases` | client.servers.databases.store | `ServerDatabasesController@store` |
| done | DELETE | `/server/{server}/databases/{database}` | client.servers.databases.destroy | `ServerDatabasesController@destroy` |
| done | POST | `/server/{server}/databases/{database}/rotate-password` | client.servers.databases.rotate-password | `ServerDatabasesController@rotatePassword` |
| done | GET | `/server/{server}/files` | client.servers.files | `ServerFilesController@show` |
| done | GET | `/server/{server}/networking/allocations` | client.servers.allocations | `ServerAllocationsController@index` |
| done | POST | `/server/{server}/networking/allocations` | client.servers.allocations.store | `ServerAllocationsController@store` |
| done | PATCH | `/server/{server}/networking/allocations/primary` | client.servers.allocations.primary.update | `ServerAllocationsController@updatePrimary` |
| done | DELETE | `/server/{server}/networking/allocations/{allocation}` | client.servers.allocations.destroy | `ServerAllocationsController@destroy` |
| done | GET | `/server/{server}/networking/firewall` | client.servers.firewall | `ServerFirewallController@index` |
| done | POST | `/server/{server}/networking/firewall` | client.servers.firewall.store | `ServerFirewallController@store` |
| done | DELETE | `/server/{server}/networking/firewall/{rule}` | client.servers.firewall.destroy | `ServerFirewallController@destroy` |
| done | GET | `/server/{server}/networking/interconnect` | client.servers.interconnect | `ServerInterconnectController@index` |
| done | POST | `/server/{server}/networking/interconnect` | client.servers.interconnect.store | `ServerInterconnectController@store` |
| done | DELETE | `/server/{server}/networking/interconnect/{interconnect}` | client.servers.interconnect.destroy | `ServerInterconnectController@destroy` |
| done | POST | `/server/{server}/networking/interconnect/{interconnect}/add-server` | client.servers.interconnect.add-server | `ServerInterconnectController@addServer` |
| done | POST | `/server/{server}/networking/interconnect/{interconnect}/join` | client.servers.interconnect.join | `ServerInterconnectController@join` |
| done | POST | `/server/{server}/networking/interconnect/{interconnect}/leave` | client.servers.interconnect.leave | `ServerInterconnectController@leave` |
| done | POST | `/server/{server}/networking/interconnect/{interconnect}/remove-server` | client.servers.interconnect.remove-server | `ServerInterconnectController@removeServer` |
| done | GET | `/server/{server}/settings` | client.servers.settings | `ServerSettingsController@show` |
| done | PATCH | `/server/{server}/settings/general` | client.servers.settings.general.update | `ServerSettingsController@updateGeneral` |
| done | PATCH | `/server/{server}/settings/startup` | client.servers.settings.startup.update | `ServerSettingsController@updateStartup` |
| done | GET | `/server/{server}/users` | client.servers.users | `ServerUsersController@index` |
| done | POST | `/server/{server}/users` | client.servers.users.store | `ServerUsersController@store` |
| done | DELETE | `/server/{server}/users/{serverUser}` | client.servers.users.destroy | `ServerUsersController@destroy` |
| done | PATCH | `/server/{server}/users/{serverUser}` | client.servers.users.update | `ServerUsersController@update` |
| done | GET | `/server/{server}/workflows` | client.servers.workflows | `ServerWorkflowsController@index` |
| done | POST | `/server/{server}/workflows` | client.servers.workflows.store | `ServerWorkflowsController@store` |
| done | DELETE | `/server/{server}/workflows/{workflow}` | client.servers.workflows.destroy | `ServerWorkflowsController@destroy` |
| done | PATCH | `/server/{server}/workflows/{workflow}` | client.servers.workflows.update | `ServerWorkflowsController@update` |

### (C) Daemon API, public/client API and API docs (142/144 done, 2 n/a)

| Status | Method | URI | Name | PHP action |
|---|---|---|---|---|
| done | POST | `/api/daemon/enroll` | daemon.enroll | `ConfigurationController@store` |
| done | POST | `/api/daemon/heartbeat` | daemon.heartbeat | `HeartbeatController@store` |
| done | POST | `/api/daemon/servers/{server}/runtime` | daemon.servers.runtime | `ServerRuntimeController@store` |
| done | GET | `/api/daemon/servers/{server}/sync` | daemon.servers.sync | `ServerSyncController@show` |
| done | POST | `/api/daemon/sftp/auth` | daemon.sftp.auth | `SftpAuthController@store` |
| done | GET | `/api/v1/application/activity` | api.v1.application.activity.index | `ActivityController@index` |
| done | GET | `/api/v1/application/api-keys` | api.v1.application.api-keys.index | `ApiKeyController@index` |
| done | POST | `/api/v1/application/api-keys` | api.v1.application.api-keys.store | `ApiKeyController@store` |
| done | DELETE | `/api/v1/application/api-keys/bulk` | api.v1.application.api-keys.bulk-destroy | `ApiKeyController@bulkDestroy` |
| done | DELETE | `/api/v1/application/api-keys/{apiKey}` | api.v1.application.api-keys.destroy | `ApiKeyController@destroy` |
| done | GET | `/api/v1/application/api-keys/{apiKey}` | api.v1.application.api-keys.show | `ApiKeyController@show` |
| done | PATCH | `/api/v1/application/api-keys/{apiKey}` | api.v1.application.api-keys.update | `ApiKeyController@update` |
| done | GET | `/api/v1/application/cargo` | api.v1.application.cargo.index | `CargoController@index` |
| done | POST | `/api/v1/application/cargo` | api.v1.application.cargo.store | `CargoController@store` |
| done | DELETE | `/api/v1/application/cargo/bulk` | api.v1.application.cargo.bulk-destroy | `CargoController@bulkDestroy` |
| done | POST | `/api/v1/application/cargo/import` | api.v1.application.cargo.import | `CargoController@import` |
| done | DELETE | `/api/v1/application/cargo/{cargo}` | api.v1.application.cargo.destroy | `CargoController@destroy` |
| done | GET | `/api/v1/application/cargo/{cargo}` | api.v1.application.cargo.show | `CargoController@show` |
| done | PATCH | `/api/v1/application/cargo/{cargo}` | api.v1.application.cargo.update | `CargoController@update` |
| done | GET | `/api/v1/application/database-hosts` | api.v1.application.database-hosts.index | `DatabaseHostController@index` |
| done | POST | `/api/v1/application/database-hosts` | api.v1.application.database-hosts.store | `DatabaseHostController@store` |
| done | DELETE | `/api/v1/application/database-hosts/bulk` | api.v1.application.database-hosts.bulk-destroy | `DatabaseHostController@bulkDestroy` |
| done | DELETE | `/api/v1/application/database-hosts/{databaseHost}` | api.v1.application.database-hosts.destroy | `DatabaseHostController@destroy` |
| done | GET | `/api/v1/application/database-hosts/{databaseHost}` | api.v1.application.database-hosts.show | `DatabaseHostController@show` |
| done | PATCH | `/api/v1/application/database-hosts/{databaseHost}` | api.v1.application.database-hosts.update | `DatabaseHostController@update` |
| done | POST | `/api/v1/application/database-hosts/{databaseHost}/test` | api.v1.application.database-hosts.test | `DatabaseHostController@testConnection` |
| done | GET | `/api/v1/application/depot` | api.v1.application.depot.index | `DepotController@index` |
| done | DELETE | `/api/v1/application/depot/{key}` | api.v1.application.depot.destroy | `DepotController@destroy` |
| done | POST | `/api/v1/application/depot/{key}/install` | api.v1.application.depot.install | `DepotController@install` |
| done | GET | `/api/v1/application/locations` | api.v1.application.locations.index | `LocationController@index` |
| done | POST | `/api/v1/application/locations` | api.v1.application.locations.store | `LocationController@store` |
| done | DELETE | `/api/v1/application/locations/bulk` | api.v1.application.locations.bulk-destroy | `LocationController@bulkDestroy` |
| done | DELETE | `/api/v1/application/locations/{location}` | api.v1.application.locations.destroy | `LocationController@destroy` |
| done | GET | `/api/v1/application/locations/{location}` | api.v1.application.locations.show | `LocationController@show` |
| done | PATCH | `/api/v1/application/locations/{location}` | api.v1.application.locations.update | `LocationController@update` |
| done | GET | `/api/v1/application/nodes` | api.v1.application.nodes.index | `NodeController@index` |
| done | POST | `/api/v1/application/nodes` | api.v1.application.nodes.store | `NodeController@store` |
| done | DELETE | `/api/v1/application/nodes/bulk` | api.v1.application.nodes.bulk-destroy | `NodeController@bulkDestroy` |
| done | DELETE | `/api/v1/application/nodes/{node}` | api.v1.application.nodes.destroy | `NodeController@destroy` |
| done | GET | `/api/v1/application/nodes/{node}` | api.v1.application.nodes.show | `NodeController@show` |
| done | PATCH | `/api/v1/application/nodes/{node}` | api.v1.application.nodes.update | `NodeController@update` |
| done | GET | `/api/v1/application/nodes/{node}/allocations` | api.v1.application.nodes.allocations.index | `NodeAllocationController@index` |
| done | POST | `/api/v1/application/nodes/{node}/allocations` | api.v1.application.nodes.allocations.store | `NodeAllocationController@store` |
| done | DELETE | `/api/v1/application/nodes/{node}/allocations/bulk` | api.v1.application.nodes.allocations.bulk-destroy | `NodeAllocationController@bulkDestroy` |
| done | DELETE | `/api/v1/application/nodes/{node}/allocations/{allocation}` | api.v1.application.nodes.allocations.destroy | `NodeAllocationController@destroy` |
| done | POST | `/api/v1/application/nodes/{node}/configuration-token` | api.v1.application.nodes.configure-token | `NodeController@configurationToken` |
| done | GET | `/api/v1/application/overview` | api.v1.application.overview | `OverviewController@show` |
| done | GET | `/api/v1/application/permissions` | api.v1.application.permissions.index | `OverviewController@permissions` |
| done | GET | `/api/v1/application/servers` | api.v1.application.servers.index | `ServerController@index` |
| done | POST | `/api/v1/application/servers` | api.v1.application.servers.store | `ServerController@store` |
| done | DELETE | `/api/v1/application/servers/bulk` | api.v1.application.servers.bulk-destroy | `ServerController@bulkDestroy` |
| done | DELETE | `/api/v1/application/servers/{server}` | api.v1.application.servers.destroy | `ServerController@destroy` |
| done | GET | `/api/v1/application/servers/{server}` | api.v1.application.servers.show | `ServerController@show` |
| done | PATCH | `/api/v1/application/servers/{server}` | api.v1.application.servers.update | `ServerController@update` |
| done | GET | `/api/v1/application/servers/{server}/allocations` | api.v1.application.servers.allocations.index | `ServerAllocationController@index` |
| done | POST | `/api/v1/application/servers/{server}/allocations` | api.v1.application.servers.allocations.store | `ServerAllocationController@store` |
| done | PATCH | `/api/v1/application/servers/{server}/allocations/primary` | api.v1.application.servers.allocations.primary.update | `ServerAllocationController@updatePrimary` |
| done | DELETE | `/api/v1/application/servers/{server}/allocations/{allocation}` | api.v1.application.servers.allocations.destroy | `ServerAllocationController@destroy` |
| done | GET | `/api/v1/application/servers/{server}/install-log` | api.v1.application.servers.install-log | `ServerController@installLog` |
| done | POST | `/api/v1/application/servers/{server}/reinstall` | api.v1.application.servers.reinstall | `ServerController@reinstall` |
| done | PATCH | `/api/v1/application/servers/{server}/startup` | api.v1.application.servers.update-startup | `ServerController@updateStartup` |
| done | POST | `/api/v1/application/servers/{server}/transfer` | api.v1.application.servers.transfer | `ServerController@transfer` |
| done | POST | `/api/v1/application/servers/{server}/transfer/cancel` | api.v1.application.servers.transfer.cancel | `ServerController@cancelTransfer` |
| done | GET | `/api/v1/application/settings` | api.v1.application.settings.show | `SettingController@show` |
| done | PATCH | `/api/v1/application/settings` | api.v1.application.settings.update | `SettingController@update` |
| done | GET | `/api/v1/application/users` | api.v1.application.users.index | `UserController@index` |
| done | POST | `/api/v1/application/users` | api.v1.application.users.store | `UserController@store` |
| done | DELETE | `/api/v1/application/users/bulk` | api.v1.application.users.bulk-destroy | `UserController@bulkDestroy` |
| done | DELETE | `/api/v1/application/users/{user}` | api.v1.application.users.destroy | `UserController@destroy` |
| done | GET | `/api/v1/application/users/{user}` | api.v1.application.users.show | `UserController@show` |
| done | PATCH | `/api/v1/application/users/{user}` | api.v1.application.users.update | `UserController@update` |
| done | POST | `/api/v1/application/users/{user}/suspend` | api.v1.application.users.suspend | `UserController@suspend` |
| done | POST | `/api/v1/application/users/{user}/unsuspend` | api.v1.application.users.unsuspend | `UserController@unsuspend` |
| done | GET | `/api/v1/client/account` | api.v1.client.account.show | `AccountController@show` |
| done | PATCH | `/api/v1/client/account` | api.v1.client.account.update | `AccountController@update` |
| done | GET | `/api/v1/client/account/activity` | api.v1.client.account.activity.index | `AccountController@activity` |
| done | GET | `/api/v1/client/account/api-keys` | api.v1.client.account.api-keys.index | `AccountApiKeyController@index` |
| done | POST | `/api/v1/client/account/api-keys` | api.v1.client.account.api-keys.store | `AccountApiKeyController@store` |
| done | DELETE | `/api/v1/client/account/api-keys/{apiKey}` | api.v1.client.account.api-keys.destroy | `AccountApiKeyController@destroy` |
| done | GET | `/api/v1/client/account/api-keys/{apiKey}` | api.v1.client.account.api-keys.show | `AccountApiKeyController@show` |
| done | PATCH | `/api/v1/client/account/api-keys/{apiKey}` | api.v1.client.account.api-keys.update | `AccountApiKeyController@update` |
| done | PUT | `/api/v1/client/account/password` | api.v1.client.account.password.update | `AccountController@updatePassword` |
| done | GET | `/api/v1/client/account/sessions` | api.v1.client.account.sessions.index | `AccountController@sessions` |
| done | DELETE | `/api/v1/client/account/sessions/{session}` | api.v1.client.account.sessions.destroy | `AccountController@destroySession` |
| done | GET | `/api/v1/client/permissions` | api.v1.client.permissions.index | `PermissionController@index` |
| done | GET | `/api/v1/client/servers` | api.v1.client.servers.index | `ServerController@index` |
| done | GET | `/api/v1/client/servers/{server}` | api.v1.client.servers.show | `ServerController@show` |
| done | GET | `/api/v1/client/servers/{server}/backups` | api.v1.client.servers.backups.index | `ServerBackupController@index` |
| done | POST | `/api/v1/client/servers/{server}/backups` | api.v1.client.servers.backups.store | `ServerBackupController@store` |
| done | DELETE | `/api/v1/client/servers/{server}/backups/{backup}` | api.v1.client.servers.backups.destroy | `ServerBackupController@destroy` |
| done | GET | `/api/v1/client/servers/{server}/backups/{backup}` | api.v1.client.servers.backups.show | `ServerBackupController@show` |
| done | GET | `/api/v1/client/servers/{server}/backups/{backup}/download` | api.v1.client.servers.backups.download | `ServerBackupController@download` |
| done | POST | `/api/v1/client/servers/{server}/backups/{backup}/restore` | api.v1.client.servers.backups.restore | `ServerBackupController@restore` |
| done | GET | `/api/v1/client/servers/{server}/databases` | api.v1.client.servers.databases.index | `ServerDatabaseController@index` |
| done | POST | `/api/v1/client/servers/{server}/databases` | api.v1.client.servers.databases.store | `ServerDatabaseController@store` |
| done | GET | `/api/v1/client/servers/{server}/databases/hosts` | api.v1.client.servers.databases.hosts | `ServerDatabaseController@hosts` |
| done | DELETE | `/api/v1/client/servers/{server}/databases/{database}` | api.v1.client.servers.databases.destroy | `ServerDatabaseController@destroy` |
| done | POST | `/api/v1/client/servers/{server}/databases/{database}/rotate-password` | api.v1.client.servers.databases.rotate-password | `ServerDatabaseController@rotatePassword` |
| done | POST | `/api/v1/client/servers/{server}/files/archive` | api.v1.client.servers.files.archive | `ServerFileController@archive` |
| done | GET | `/api/v1/client/servers/{server}/files/contents` | api.v1.client.servers.files.contents | `ServerFileController@contents` |
| done | PUT | `/api/v1/client/servers/{server}/files/contents` | api.v1.client.servers.files.contents.update | `ServerFileController@updateContents` |
| done | POST | `/api/v1/client/servers/{server}/files/copy` | api.v1.client.servers.files.copy | `ServerFileController@copy` |
| done | POST | `/api/v1/client/servers/{server}/files/create-file` | api.v1.client.servers.files.store | `ServerFileController@storeFile` |
| done | POST | `/api/v1/client/servers/{server}/files/create-folder` | api.v1.client.servers.files.directories.store | `ServerFileController@storeDirectory` |
| done | DELETE | `/api/v1/client/servers/{server}/files/delete` | api.v1.client.servers.files.destroy | `ServerFileController@destroy` |
| done | POST | `/api/v1/client/servers/{server}/files/extract` | api.v1.client.servers.files.extract | `ServerFileController@extract` |
| done | GET | `/api/v1/client/servers/{server}/files/list` | api.v1.client.servers.files.list | `ServerFileController@index` |
| done | POST | `/api/v1/client/servers/{server}/files/move` | api.v1.client.servers.files.move | `ServerFileController@move` |
| done | PATCH | `/api/v1/client/servers/{server}/files/permissions` | api.v1.client.servers.files.permissions.update | `ServerFileController@updatePermissions` |
| done | PATCH | `/api/v1/client/servers/{server}/files/rename` | api.v1.client.servers.files.rename | `ServerFileController@rename` |
| done | POST | `/api/v1/client/servers/{server}/files/upload` | api.v1.client.servers.files.upload | `ServerFileController@upload` |
| done | GET | `/api/v1/client/servers/{server}/networking/allocations` | api.v1.client.servers.allocations.index | `ServerAllocationController@index` |
| done | POST | `/api/v1/client/servers/{server}/networking/allocations` | api.v1.client.servers.allocations.store | `ServerAllocationController@store` |
| done | PATCH | `/api/v1/client/servers/{server}/networking/allocations/primary` | api.v1.client.servers.allocations.primary.update | `ServerAllocationController@updatePrimary` |
| done | DELETE | `/api/v1/client/servers/{server}/networking/allocations/{allocation}` | api.v1.client.servers.allocations.destroy | `ServerAllocationController@destroy` |
| done | GET | `/api/v1/client/servers/{server}/networking/firewall` | api.v1.client.servers.firewall.index | `ServerFirewallController@index` |
| done | POST | `/api/v1/client/servers/{server}/networking/firewall` | api.v1.client.servers.firewall.store | `ServerFirewallController@store` |
| done | DELETE | `/api/v1/client/servers/{server}/networking/firewall/{rule}` | api.v1.client.servers.firewall.destroy | `ServerFirewallController@destroy` |
| done | GET | `/api/v1/client/servers/{server}/networking/interconnect` | api.v1.client.servers.interconnect.index | `ServerInterconnectController@index` |
| done | POST | `/api/v1/client/servers/{server}/networking/interconnect` | api.v1.client.servers.interconnect.store | `ServerInterconnectController@store` |
| done | DELETE | `/api/v1/client/servers/{server}/networking/interconnect/{interconnect}` | api.v1.client.servers.interconnect.destroy | `ServerInterconnectController@destroy` |
| done | POST | `/api/v1/client/servers/{server}/networking/interconnect/{interconnect}/add-server` | api.v1.client.servers.interconnect.add-server | `ServerInterconnectController@addServer` |
| done | POST | `/api/v1/client/servers/{server}/networking/interconnect/{interconnect}/join` | api.v1.client.servers.interconnect.join | `ServerInterconnectController@join` |
| done | POST | `/api/v1/client/servers/{server}/networking/interconnect/{interconnect}/leave` | api.v1.client.servers.interconnect.leave | `ServerInterconnectController@leave` |
| done | POST | `/api/v1/client/servers/{server}/networking/interconnect/{interconnect}/remove-server` | api.v1.client.servers.interconnect.remove-server | `ServerInterconnectController@removeServer` |
| done | POST | `/api/v1/client/servers/{server}/power` | api.v1.client.servers.power | `ServerController@power` |
| done | GET | `/api/v1/client/servers/{server}/settings` | api.v1.client.servers.settings.show | `ServerSettingController@show` |
| done | PATCH | `/api/v1/client/servers/{server}/settings/general` | api.v1.client.servers.settings.general.update | `ServerSettingController@updateGeneral` |
| done | PATCH | `/api/v1/client/servers/{server}/settings/startup` | api.v1.client.servers.settings.startup.update | `ServerSettingController@updateStartup` |
| done | GET | `/api/v1/client/servers/{server}/users` | api.v1.client.servers.users.index | `ServerUserController@index` |
| done | POST | `/api/v1/client/servers/{server}/users` | api.v1.client.servers.users.store | `ServerUserController@store` |
| done | DELETE | `/api/v1/client/servers/{server}/users/{serverUser}` | api.v1.client.servers.users.destroy | `ServerUserController@destroy` |
| done | PATCH | `/api/v1/client/servers/{server}/users/{serverUser}` | api.v1.client.servers.users.update | `ServerUserController@update` |
| done | GET | `/api/v1/client/servers/{server}/websocket` | api.v1.client.servers.websocket | `ServerController@websocket` |
| done | GET | `/api/v1/client/servers/{server}/workflows` | api.v1.client.servers.workflows.index | `ServerWorkflowController@index` |
| done | POST | `/api/v1/client/servers/{server}/workflows` | api.v1.client.servers.workflows.store | `ServerWorkflowController@store` |
| done | DELETE | `/api/v1/client/servers/{server}/workflows/{workflow}` | api.v1.client.servers.workflows.destroy | `ServerWorkflowController@destroy` |
| done | GET | `/api/v1/client/servers/{server}/workflows/{workflow}` | api.v1.client.servers.workflows.show | `ServerWorkflowController@show` |
| done | PATCH | `/api/v1/client/servers/{server}/workflows/{workflow}` | api.v1.client.servers.workflows.update | `ServerWorkflowController@update` |
| done | GET | `/api/v1/health` | api.v1.health | `ApiDocsController@health` |
| done | GET | `/api/v1/openapi.json` | api.v1.openapi | `ApiDocsController@schema` |
| done | GET | `/docs/api` | docs.api | `ApiDocsController@show` |
| n/a | GET | `/storage/{path}` | storage.local | `Closure` |
| n/a | PUT | `/storage/{path}` | storage.local.upload | `Closure` |

### Framework (1/1 done)

| Status | Method | URI | Name | PHP action |
|---|---|---|---|---|
| done | GET | `/up` | - | `Closure` |


