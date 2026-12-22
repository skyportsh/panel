# Skyport panel architecture

The panel is built on [Laravel for Rust](https://crates.io/crates/laravel-rust) (`laravel-rust`
0.1.4, `inertia-laravel-rust` 0.1.1), with the React front end in `resources/js`. It runs
unchanged on databases, `.env` files and `APP_KEY`s from the earlier PHP releases of the panel.

- [Compatibility with existing installs](#compatibility-with-existing-installs)
- [Development](#development)
- [Testing](#testing)
- [Module layout](#module-layout)
- [Conventions](#conventions)
- [Routes and Wayfinder](#routes-and-wayfinder)
- [Authentication](#authentication)
- [Console commands](#console-commands)
- [Environment variables](#environment-variables)
- [Known gaps and differences](#known-gaps-and-differences)

## Compatibility with existing installs

- **Drop-in database.** The Rust migrations (`database/migrations/*.rs`) build exactly the
  schema the PHP migrations build, on SQLite, PostgreSQL and MySQL/MariaDB, and are recorded
  under the PHP file names, so an existing panel database counts as migrated. On SQLite, PHP
  builds a new database from its schema dump (`database/schema/sqlite-schema.sql`, from before
  the migrations were squashed), which differs from what the migrations build on MySQL and
  PostgreSQL in a few column types, defaults, `CHECK` constraints and indexes; on SQLite the Rust
  migrations build the dump's version, so a database migrated from scratch matches one built from
  the dump (`tests/schema_test.rs`). SQL Server, which Laravel supports, is not supported: the
  framework has no `sqlsrv` driver. SQLite connections run in WAL mode with a 5-second busy
  timeout (`config::database::SQLITE_PRAGMAS`); the PHP panel used SQLite's rollback journal.
  Switching sets the mode in the database file, and PHP reads a WAL database just as well.
- **PHP-written values stay readable both ways.** `support::php_crypt` reads and writes Laravel's
  encrypter payloads (`encrypt`, `encryptString`, the `encrypted` casts, Fortify's two-factor
  columns), so either panel can read what the other wrote. `APP_PREVIOUS_KEYS` works as in PHP.
- **Password hashes.** PHP writes argon2id by default and also accepts bcrypt (`$2y$`) and
  argon2i. The Rust panel verifies all three (`support::hashing::verify_password`) and writes
  bcrypt, which PHP verifies too, so rolling back to PHP keeps every password working.
- **Same URLs, methods and props.** Every route keeps the PHP URI and methods, and every page
  receives the props the PHP controller sent, so `resources/js` works unchanged.

## Development

```sh
cargo test                                # every test; RUST_TEST_THREADS=4 is set in .cargo/config.toml
cargo run -q -- wayfinder:generate        # after changing a route in src/routes/manifest.rs
bun install --frozen-lockfile && bun run dev   # the front end with Vite
cargo run -q -- serve                     # the panel
```

`rust-toolchain.toml` pins the toolchain. Tests need the `sqlite3` command-line tool, which loads
the schema dump. The framework's own documentation ships in the `laravel-rust` crate
(`~/.cargo/registry/src/index.crates.io-*/laravel-rust-0.1.4/docs/*.md`); read it before using an
API, and the source of the `laravel-rust-*` crates answers the rest.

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
  drivers/               Session, cache, and queue stores over the PHP panel's tables; smtp and sendmail mail transports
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
tests/*_test.rs          Feature tests (`#[laravel::test]`)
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
`user_activities` using `action_for(route_name)`, the table of action names. A handler adds
details or overrides the action with `AuditContext::put(..)`. Add an entry to `action_for` when you
add a mutating route.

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

The targets are 90% line coverage and a 75% mutation score, so every route ships with tests for
each of its branches.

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
- `tests/home_test.rs` fails when the app doesn't register a route in the manifest, or registers
  one that isn't in it.
- In Rust, link to routes with `route!(handler, ..)` / `redirect!(handler)`, or by name with
  `routes::path("client.servers.files", &[&id])`.

A new route is added to `manifest.rs` by hand, then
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

Console commands are subcommands of the panel binary (`./target/release/skyport-panel
<command>`, or `cargo run -q -- <command>` while developing; `skyport-panel list` shows them all).
They live in `src/console/` and are tested in `tests/console_test.rs` and `tests/telemetry_test.rs`.

| Command | Notes |
| --- | --- |
| `user:create [--name=] [--email=] [--password= \| --password-file=] [--admin]` | Asks for what's missing. The password is asked for with hidden input; `--password-file` reads it from the first line of a file (what the installer uses), and `--password` still works but warns that it lands in shell history and the process list. Without `--admin` it asks whether the user is an administrator (no, with `--no-interaction`). The name, a unique email and a password of 8+ characters are required; the user is created verified and pending server invitations to the email are linked. |
| `environment:setup [--url=] [--db-connection=sqlite] [--db-host= --db-port= --db-database= --db-username= --db-password=] [--cache= --queue= --session=]` | Writes the production values into `.env` (from `.env.example` when missing); the `DB_*` options are written only for `mysql`. A value with a line break or NUL byte is refused before anything is written, other values are quoted and escaped, and the file is made `0600`. |
| `telemetry:report [--event=heartbeat\|install] [--dry-run]` | See below. |
| `wayfinder:generate` | Regenerates the front end's route helpers (see [Routes and Wayfinder](#routes-and-wayfinder)). |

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

**Queue worker**: `QUEUE_CONNECTION=database` dispatches jobs such as `CleanupTransferSource` and
verification/reset emails into the `jobs` table (`drivers::PhpDatabaseQueue`). Run a worker
alongside the panel in production:

```sh
./target/release/skyport-panel queue:work --sleep=3
```

**Schedule**: `src/console/mod.rs` schedules `telemetry:report --event=heartbeat` daily, without
overlapping (PHP's `routes/console.php`). As with PHP, run the scheduler from cron every minute:

```cron
* * * * * cd /path/to/panel && ./target/release/skyport-panel schedule:run >> /dev/null 2>&1
```

`without_overlapping` needs a cache store shared between processes (`CACHE_STORE=database`, as
`environment:setup` writes).

`environment:setup` copies `.env.example` unchanged; the panel reads its PHP values as described
in [the PHP `.env`](#environment-variables).

## Environment variables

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
`emergency` map to the nearest); `RUST_LOG` wins over it. `.env.example` ships `LOG_LEVEL=warn`
for production so `sqlx::query` debug statements do not fill the disk; set `LOG_DAILY_DAYS=14`
(default `14`, `0` to keep all) to bound retention, or pair with `logrotate` if forwarding logs
externally. `LOG_DEPRECATIONS_CHANNEL` is ignored: the Rust panel logs no PHP deprecations. An
unset `LOG_CHANNEL` means `stderr` (PHP: `stack`).

**Drivers**. `CACHE_STORE=array` is `memory` and `file` is `database` (no file store);
`SESSION_DRIVER=array` is `memory`; `QUEUE_CONNECTION=deferred` or `background` is `sync`;
`BROADCAST_CONNECTION=log` and `null` work as in PHP. `REDIS_HOST`, `REDIS_PORT`, `REDIS_USERNAME`
and `REDIS_PASSWORD` become `REDIS_URL` when it isn't set. Unset, `CACHE_STORE` and
`SESSION_DRIVER` take the framework's defaults (`memory`, `cookie`) rather than PHP's
(`database`); `.env.example` and `environment:setup` always set them.

**Not read by the Rust panel** (harmless, left in `.env`): `APP_LOCALE`, `APP_FALLBACK_LOCALE`,
`APP_FAKER_LOCALE`, `APP_MAINTENANCE_DRIVER`, `PHP_CLI_SERVER_WORKERS`, `HASH_DRIVER` and
`ARGON_*` (the panel writes bcrypt and verifies PHP's hashes, see
[compatibility](#compatibility-with-existing-installs)), `MEMCACHED_HOST`, `REDIS_CLIENT`,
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
  framework and aren't in the manifest.
- **`/storage/{path}` (GET and PUT)** is not applicable: the framework serves local storage through
  its own disk mount (`/storage/private/local`, with signed URLs), and nothing issues
  temporary URLs, so `console::routes::NOT_APPLICABLE` lists both routes.
