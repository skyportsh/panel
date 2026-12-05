//! Port of `TelemetrySecurityTest`: the `telemetry:report` command and the telemetry service.
//! Every test fakes the HTTP client and refuses stray requests, so nothing leaves the machine.

use std::path::{Path, PathBuf};

use app::console::telemetry::sanitizer::sanitize_error_message;
use app::console::telemetry::{ErrorEntry, Telemetry};
use app::models::{Node, User};
use app::services::app_settings;
use app::testing::TEST_APP_KEY;
use laravel::http::client::{self, HttpFake};
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const ENDPOINT: &str = "https://telemetry.skyport.dev/v1/report";

fn sha256(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

/// The fake telemetry server, accepting reports with a `201`.
fn accepting() -> HttpFake {
    client::fake()
        .with(
            "telemetry.skyport.dev/v1/report",
            client::response().status(201).json(json!({ "ok": true })),
        )
        .prevent_stray_requests()
}

fn nothing_allowed() -> HttpFake {
    client::fake().prevent_stray_requests()
}

/// PHP's `beforeEach`: telemetry on and pointed at the public endpoint.
fn enabled() -> Application {
    app::testing::configure()
        .with_env("SKYPORT_TELEMETRY_ENABLED", "true")
        .with_env("SKYPORT_TELEMETRY_ENDPOINT", ENDPOINT)
        .create()
}

fn telemetry() -> Telemetry {
    Telemetry::current().with_endpoint(ENDPOINT)
}

#[laravel::test(app = enabled)]
async fn the_service_does_not_hardcode_a_static_bearer_token(_app: Application) {
    let source =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/console/telemetry/service.rs"))
            .unwrap();

    assert!(!source.contains("TELEMETRY_API_KEY"));
    assert!(!source.contains(".token("));
    assert!(!regex::Regex::new(r"(?i)[a-f0-9]{64}").unwrap().is_match(&source));
}

#[laravel::test(app = enabled)]
async fn public_telemetry_is_sent_without_an_authorization_header(_app: Application) {
    let http = accepting();
    let telemetry = telemetry();

    assert!(telemetry.is_configured());
    assert!(telemetry.report_install().await);

    http.assert_sent(|request| request.url() == ENDPOINT && request.header("authorization").is_none());
    http.assert_sent(|request| {
        let data = request.data();
        data["event"] == "install" && data["instance_id"] == sha256(TEST_APP_KEY) && data["timestamp"].is_string()
    });
}

#[laravel::test(app = enabled)]
async fn non_https_non_loopback_and_credentialed_endpoints_are_rejected(_app: Application) {
    let http = nothing_allowed();

    for endpoint in [
        "http://telemetry.skyport.dev/v1/report",
        "https://user:pass@telemetry.skyport.dev/v1/report",
        "https://telemetry.skyport.dev/v1/report?key=123",
        "https://telemetry.skyport.dev/v1/report#frag",
        "javascript://telemetry.skyport.dev/%0aalert(1)",
        "",
        "not a url",
    ] {
        let telemetry = telemetry().with_endpoint(endpoint);
        assert!(!telemetry.is_configured(), "{endpoint}");
        assert!(!telemetry.report_install().await, "{endpoint}");
    }

    http.assert_nothing_sent();
}

#[laravel::test(app = enabled)]
async fn report_install_is_skipped_when_the_app_key_is_empty(_app: Application) {
    let http = nothing_allowed();

    assert!(!telemetry().with_app_key("").report_install().await);

    http.assert_nothing_sent();
}

#[laravel::test(app = enabled)]
async fn loopback_http_endpoints_are_allowed_and_redirects_fail_the_report(_app: Application) {
    let http = client::fake()
        .with(
            "127.0.0.1:3000/v1/report",
            client::response()
                .status(302)
                .header("Location", "https://evil.example/steal"),
        )
        .prevent_stray_requests();
    let telemetry = telemetry().with_endpoint("http://127.0.0.1:3000/v1/report");

    assert!(telemetry.is_configured());
    assert!(!telemetry.report_install().await);

    http.assert_sent_count(1);
    http.assert_sent(|request| {
        request.url() == "http://127.0.0.1:3000/v1/report" && request.header("authorization").is_none()
    });
    http.assert_not_sent(|request| request.url().contains("evil.example"));
}

#[laravel::test(app = enabled)]
async fn rate_limited_responses_are_not_retried(_app: Application) {
    let http = client::fake()
        .with(
            "telemetry.skyport.dev/*",
            client::response()
                .status(429)
                .json(json!({ "error": "Too many requests" })),
        )
        .prevent_stray_requests();

    assert!(!telemetry().report_install().await);

    http.assert_sent_count(1);
}

#[laravel::test(app = enabled)]
async fn server_errors_and_connection_failures_are_retried_once(_app: Application) {
    let http = client::fake()
        .with(
            "telemetry.skyport.dev/*",
            client::sequence().push(503).push(client::failed_connection()).push(201),
        )
        .prevent_stray_requests();

    assert!(!telemetry().report_install().await, "two attempts, both failed");
    http.assert_sent_count(2);
    assert!(telemetry().report_install().await, "the third response succeeds");
    http.assert_sent_count(3);
}

#[laravel::test(app = enabled)]
async fn heartbeats_sanitize_every_error_and_merge_collapsed_duplicates(_app: Application) {
    let http = accepting();

    let sent = telemetry()
        .report_heartbeat(&[
            ErrorEntry::new(
                "error",
                "SQLSTATE[28000] Access denied for user alice@example.com from 192.168.1.42 at /var/www/panel/app/Http/Controllers/AuthController.php (Connection: mysql, SQL: select * from users\nwhere password = 's3cr3t') {\"userId\":99,\"exception\":\"[object] (QueryException)\"}",
                2,
            ),
            ErrorEntry::new(
                "error",
                "SQLSTATE[28000] Access denied for user bob@corp.org from 10.0.0.8 at /home/deploy/panel/app/Http/Controllers/UserController.php (Connection: mysql, SQL: select * from users\nwhere password = 'other') {\"userId\":100,\"exception\":\"[object] (QueryException)\"}",
                3,
            ),
            ErrorEntry::new(
                "critical",
                r#"Upstream failed at 14:22:09 with access_token=tok_abc db_password="mypass" "secret":"jsecret" sk_live_51AbCdEf123456 ghp_1234567890abcdefghij1234567890 AKIAIOSFODNN7EXAMPLE https://admin:p@ssword@api.internal.local/cb#access_token=fragsecret redis://cache.local:6379?auth=redissecret APP_KEY=base64:ZmFrZWtleTEyMzQ1Njc4OTA= key=deadbeefdeadbeefdeadbeefdeadbeef at C:\Users\admin\panel\.env from 2001:db8:: and ::ffff:192.0.2.1"#,
                1,
            ),
        ])
        .await;
    assert!(sent);

    let requests = http.sent();
    assert_eq!(requests.len(), 1);
    let errors = requests[0].data()["errors"].clone();
    let errors = errors.as_array().unwrap();
    assert_eq!(errors.len(), 2);
    let serialized = Value::Array(errors.clone()).to_string();
    for forbidden in [
        "alice@example.com",
        "bob@corp.org",
        "192.168.1.42",
        "10.0.0.8",
        "2001:db8::",
        "192.0.2.1",
        "/var/www/panel",
        "/home/deploy/panel",
        r"C:\\Users\\admin",
        "s3cr3t",
        "userId",
        "tok_abc",
        "mypass",
        "jsecret",
        "sk_live_51AbCdEf123456",
        "ghp_1234567890abcdefghij1234567890",
        "AKIAIOSFODNN7EXAMPLE",
        "p@ssword",
        "fragsecret",
        "redissecret",
        "ZmFrZWtleTEyMzQ1Njc4OTA=",
        "deadbeefdeadbeefdeadbeefdeadbeef",
    ] {
        assert!(!serialized.contains(forbidden), "{forbidden} leaked: {serialized}");
    }

    assert_eq!(errors[0]["count"], 5);
    let first = errors[0]["message"].as_str().unwrap();
    for expected in ["[email]", "[ip]", "[path]", "(SQL: [redacted])"] {
        assert!(first.contains(expected), "{first}");
    }
    let second = errors[1]["message"].as_str().unwrap();
    for expected in ["14:22:09", "[redacted]", "[credentials]@", "[path]", "[ip]"] {
        assert!(second.contains(expected), "{second}");
    }
}

#[test]
fn raw_sql_driver_errors_and_private_keys_are_redacted_idempotently() {
    let raw = "Duplicate entry 'alice@example.com' for key 'users_email' Key (email)=(bob@example.com) SELECT * FROM users WHERE token='secret123' -----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA\n-----END RSA PRIVATE KEY-----";

    let once = sanitize_error_message(raw);
    for leaked in ["alice@example.com", "bob@example.com", "secret123", "MIIEowIBAAKCAQEA"] {
        assert!(!once.contains(leaked), "{once}");
    }
    assert_eq!(sanitize_error_message(&once), once);

    let pair = sanitize_error_message("Failed with access_token=abc123 and Bearer mytoken123");
    assert_eq!(sanitize_error_message(&pair), pair);
    assert!(!pair.contains("[redacted]]"));
}

#[test]
fn compressed_ipv6_truncated_quoted_secrets_and_escaped_quotes_are_redacted() {
    let ipv6 = sanitize_error_message(
        "At 14:22:09 failed on fe80::1ff:fe23:4567:890a, 2001:db8:85a3::8a2e:370:7334 and [2001:db8::1:2]:8080",
    );
    assert!(ipv6.contains("14:22:09") && ipv6.contains("[ip]"), "{ipv6}");
    for leaked in ["fe80", "8a2e", "2001:db8"] {
        assert!(!ipv6.contains(leaked), "{ipv6}");
    }

    let truncated = sanitize_error_message(r#"Auth failed password="my_super_secret_pass"#);
    assert!(truncated.contains("password=[redacted]") && !truncated.contains("my_super_secret_pass"));

    let escaped = sanitize_error_message(r#"Payload "password":"abc\"leaked_tail" done"#);
    assert!(escaped.contains("password:[redacted]"), "{escaped}");
    assert!(
        !escaped.contains("abc") && !escaped.contains("leaked_tail"),
        "{escaped}"
    );

    let suffixed = sanitize_error_message(
        "Leak secret_key=my_super_secret_123 password_confirmation=MyRealPass99 jwt_secret_key=topsecretval password_hash=$2y$10$abcdef",
    );
    for expected in [
        "secret_key=[redacted]",
        "password_confirmation=[redacted]",
        "jwt_secret_key=[redacted]",
        "password_hash=[redacted]",
    ] {
        assert!(suffixed.contains(expected), "{suffixed}");
    }
    for leaked in ["my_super_secret_123", "MyRealPass99", "topsecretval", "$2y$10$abcdef"] {
        assert!(!suffixed.contains(leaked), "{suffixed}");
    }
}

#[laravel::test(app = enabled)]
async fn report_error_sends_nothing_when_sanitizing_strips_the_whole_message(_app: Application) {
    let http = nothing_allowed();

    assert!(!telemetry().report_error("error", r#"{"userId":42,"foo":"bar"}"#).await);
    assert!(!telemetry().report_error("error", r#"   {"userId":42}"#).await);

    http.assert_nothing_sent();
}

#[laravel::test(app = enabled)]
async fn other_auth_schemes_cookies_and_jwes_are_redacted_and_error_types_lowercased(_app: Application) {
    let http = accepting();

    let auth = sanitize_error_message(
        "Authorization: Token super_secret_999 | Authorization: ApiKey my_key_888 | Authorization: AWS4-HMAC-SHA256 Credential=AKIA123/sig",
    );
    assert!(auth.contains("[redacted]"));
    for leaked in ["super_secret_999", "my_key_888", "AKIA123"] {
        assert!(!auth.contains(leaked), "{auth}");
    }
    assert_eq!(sanitize_error_message(&auth), auth);

    let cookie = sanitize_error_message("Cookie: theme=dark; laravel_session=sess_secret_777");
    assert!(cookie.contains("Cookie: [redacted]") && !cookie.contains("sess_secret_777"));
    assert_eq!(sanitize_error_message(&cookie), cookie);

    let jwt = sanitize_error_message(
        "JWE eyJhbGciOiJkaXIifQ.eyJlbmMiOiJBMjU2In0.iv12345678.cipher123456.tag123456 unsigned eyJhbGciOiJub25lIn0.eyJzdWIiOiIxMjM0NSJ9. end",
    );
    assert_eq!(jwt, "JWE [jwt] unsigned [jwt] end");
    assert_eq!(sanitize_error_message(&jwt), jwt);

    assert!(telemetry().report_error("CRITICAL", "Disk full").await);
    http.assert_sent(|request| request.data()["error_type"] == "critical");
}

#[test]
fn php_array_secrets_quoted_cookies_and_digest_auth_are_redacted_without_mangling_english() {
    let php_array = sanitize_error_message(
        r#"Validation failed: 'password' => 'my_real_secret_123', ["api_key" => "super_secret_key_999"]"#,
    );
    assert!(php_array.contains("password => [redacted]") && php_array.contains("api_key => [redacted]"));
    assert!(!php_array.contains("my_real_secret_123") && !php_array.contains("super_secret_key_999"));

    let quoted = sanitize_error_message(r#"Set-Cookie: session="my_secret_cookie_val"; Path=/; HttpOnly"#);
    assert_eq!(quoted, "Set-Cookie: [redacted]");
    assert_eq!(sanitize_error_message(&quoted), quoted);

    let several = sanitize_error_message(r#"Cookie: theme="dark"; custom_auth=leakme456"#);
    assert_eq!(several, "Cookie: [redacted]");

    let digest =
        sanitize_error_message(r#"Authorization: Digest username="Mufasa", nonce="dcd98b7102dd2f", cnonce="0a4f113b""#);
    for leaked in ["Mufasa", "dcd98b7102dd2f", "0a4f113b"] {
        assert!(!digest.contains(leaked), "{digest}");
    }

    assert_eq!(
        sanitize_error_message("Token mismatch exception during Basic validation failed"),
        "Token mismatch exception during Basic validation failed"
    );
}

// --- the command --------------------------------------------------------------------------------

fn scratch_dir(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("skyport-telemetry-test-{}-{name}", std::process::id()))
}

/// Telemetry on, with a base path whose `storage/logs` the test fills.
fn enabled_in(name: &str) -> Application {
    let dir = scratch_dir(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("storage/logs")).unwrap();
    std::fs::create_dir_all(dir.join("storage/app")).unwrap();

    app::testing::configure()
        .with_env("SKYPORT_TELEMETRY_ENABLED", "true")
        .with_env("SKYPORT_TELEMETRY_ENDPOINT", ENDPOINT)
        .with_env("APP_BASE_PATH", dir.to_string_lossy().as_ref())
        .create()
}

fn monolog_log() -> Application {
    enabled_in("monolog")
}

fn rust_log() -> Application {
    enabled_in("rust")
}

#[laravel::test(app = monolog_log)]
async fn the_command_sanitizes_raw_laravel_log_entries_before_sending_the_heartbeat(app: Application) {
    let dir = scratch_dir("monolog");
    std::fs::write(
        dir.join("storage/logs/laravel.log"),
        [
            r#"[2026-11-27 12:00:00] skyport-panel.ERROR: Failed connecting to https://root:supersecret@10.20.30.40/api?token=leaked123 for admin@skyport.sh in /var/www/skyport/app/Jobs/SyncJob.php {"userId":7,"token":"raw-secret"}"#,
            r#"[2026-11-27 12:05:00] skyport-panel.ERROR: Failed connecting to https://root:anotherpass@10.20.30.41/api?token=leaked456 for ops@skyport.sh in /var/www/skyport/app/Jobs/OtherJob.php {"userId":8,"token":"raw-secret-2"}"#,
            "",
        ]
        .join("\n"),
    )
    .unwrap();
    let http = accepting();

    app.command("telemetry:report --event=heartbeat")
        .await
        .assert_successful()
        .assert_error_output_contains("Heartbeat reported with 1 error type(s).");

    http.assert_sent(|request| {
        let errors = request.data()["errors"].clone();
        let serialized = errors.to_string();
        errors
            .as_array()
            .is_some_and(|errors| errors.len() == 1 && errors[0]["count"] == 2)
            && [
                "supersecret",
                "anotherpass",
                "10.20.30.40",
                "leaked123",
                "admin@skyport.sh",
                "/var/www/skyport",
                "raw-secret",
            ]
            .iter()
            .all(|leaked| !serialized.contains(leaked))
    });
    std::fs::remove_dir_all(&dir).unwrap();
}

#[laravel::test(app = rust_log)]
async fn the_command_reads_the_rust_panels_daily_log_files(app: Application) {
    let dir = scratch_dir("rust");
    std::fs::write(
        dir.join("storage/logs/laravel.2026-12-01.log"),
        "2026-12-01T10:00:00.000000Z ERROR request{id=1 method=GET path=/a}: laravel::errors: stale error\n",
    )
    .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(
        dir.join("storage/logs/laravel.2026-12-02.log"),
        [
            "2026-12-02T10:00:00.000000Z  INFO laravel::request: fine",
            "2026-12-02T10:01:00.000000Z ERROR request{id=7f3a method=GET path=/servers/1}: laravel::errors: the daemon at 10.0.0.9 refused the connection type=\"app::daemon::Error\"",
            "2026-12-02T10:02:00.000000Z ERROR request{id=9c1b method=GET path=/servers/2}: laravel::errors: the daemon at 10.0.0.12 refused the connection type=\"app::daemon::Error\"",
            r#"{"time":"2026-12-02T10:03:00Z","level":"error","message":"queue worker crashed","target":"app"}"#,
            "",
        ]
        .join("\n"),
    )
    .unwrap();
    let http = accepting();

    app.command("telemetry:report")
        .await
        .assert_successful()
        .assert_error_output_contains("Heartbeat reported with 2 error type(s).");

    http.assert_sent(|request| {
        request.data()["errors"]
            == json!([
                { "type": "error", "message": "the daemon at [ip] refused the connection type=\"app::daemon::Error\"", "count": 2 },
                { "type": "error", "message": "queue worker crashed", "count": 1 },
            ])
    });
    std::fs::remove_dir_all(&dir).unwrap();
}

fn unconfigured() -> Application {
    app::testing::configure()
        .with_env("SKYPORT_TELEMETRY_ENABLED", "true")
        .with_env("SKYPORT_TELEMETRY_ENDPOINT", "http://telemetry.skyport.dev/insecure")
        .create()
}

#[laravel::test(app = unconfigured)]
async fn the_command_skips_cleanly_without_sending_when_the_endpoint_is_unconfigured(app: Application) {
    let http = nothing_allowed();

    app.command("telemetry:report --event=heartbeat")
        .await
        .assert_successful()
        .assert_error_output_contains("not configured");

    http.assert_nothing_sent();
}

fn opted_out() -> Application {
    app::testing::configure()
        .with_env("SKYPORT_TELEMETRY_ENABLED", "false")
        .with_env("SKYPORT_TELEMETRY_ENDPOINT", ENDPOINT)
        .create()
}

#[laravel::test(app = opted_out)]
async fn the_command_respects_the_environment_opt_out_over_the_admin_setting(app: Application) -> laravel::Result<()> {
    let http = nothing_allowed();
    app_settings::set_telemetry_enabled(true).await?;

    for event in ["heartbeat", "install"] {
        app.command(&format!("telemetry:report --event={event}"))
            .await
            .assert_successful()
            .assert_error_output_contains("Telemetry is disabled — skipping.");
    }

    http.assert_nothing_sent();

    Ok(())
}

/// Without `SKYPORT_TELEMETRY_ENABLED` the admin setting decides. Telemetry is opt-in: it is off
/// until an administrator, or the installer through `telemetry:set on`, turns it on.
#[laravel::test]
async fn the_admin_setting_decides_without_an_environment_override(app: Application) -> laravel::Result<()> {
    let http = nothing_allowed();
    let telemetry = Telemetry::current().with_endpoint(ENDPOINT);
    assert!(!telemetry.is_enabled().await, "telemetry is off by default");
    app.command("telemetry:report --event=install")
        .await
        .assert_successful()
        .assert_error_output_contains("Telemetry is disabled — skipping.");

    app.command("telemetry:set on").await.assert_successful();
    assert!(telemetry.is_enabled().await);
    app.command("telemetry:set off").await.assert_successful();
    assert!(!telemetry.is_enabled().await);
    app.command("telemetry:set maybe").await.assert_failed();
    assert!(!telemetry.is_enabled().await);

    app_settings::set_telemetry_enabled(false).await?;
    assert!(!telemetry.is_enabled().await);
    app.command("telemetry:report")
        .await
        .assert_successful()
        .assert_error_output_contains("Telemetry is disabled — skipping.");
    assert!(!telemetry.report_install().await);

    app_settings::set_telemetry_enabled(true).await?;
    assert!(telemetry.is_enabled().await);
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test(app = enabled)]
async fn heartbeats_carry_the_instance_id_metadata_totals_and_anonymised_nodes_without_pii(
    _app: Application,
) -> laravel::Result<()> {
    let http = accepting();
    User::factory()
        .admin()
        .state(|user, _| user.email("secret-admin@example.com"))
        .create()
        .await?;
    User::factory()
        .state(|user, _| user.email("secret-user@example.com"))
        .create()
        .await?;
    let node = Node::factory()
        .state(|node, _| {
            node.name("Secret-Node-EU-01")
                .fqdn("secret-node.internal.example.net")
                .status("online")
                .last_seen_at(laravel::now())
                .daemon_uuid(Some("550e8400-e29b-41d4-a716-446655440000".to_owned()))
                .daemon_version(Some("1.0.0-alpha8".to_owned()))
                .system_info(Some(json!({
                    "os": "Ubuntu 24.04 LTS",
                    "kernel_version": "6.8.0-31-generic",
                    "arch": "x86_64",
                    "cpu_threads": 16,
                    "memory_mb": 65536,
                    "docker_version": "27.1.1",
                    "cgroup_driver": "systemd",
                    "cgroup_version": "2",
                    "storage_driver": "overlay2",
                    "containers_running": 4,
                    "containers_stopped": 1,
                    "containers_total": "5",
                    "not_reported": "x",
                })))
        })
        .create()
        .await?;

    assert!(telemetry().report_heartbeat(&[]).await);

    let requests = http.sent();
    let data = requests[0].data();
    let serialized = data.to_string();
    assert_eq!(data["event"], "heartbeat");
    assert_eq!(data["instance_id"], sha256(TEST_APP_KEY));
    assert_eq!(data["panel"]["database_driver"], "sqlite");
    assert!(
        data["panel"]["database_version"]
            .as_str()
            .is_some_and(|version| version.starts_with('3'))
    );
    assert_eq!(data["totals"]["users"], 2);
    assert_eq!(data["totals"]["admins"], 1);
    assert_eq!(data["totals"]["nodes"], 1);
    assert_eq!(data["totals"]["online_nodes"], 1);
    assert_eq!(data["totals"]["locations"], 1);
    assert_eq!(
        data["nodes"],
        json!([{
            "node_id": sha256(&format!("{TEST_APP_KEY}:node:{}", node.id)),
            "status": "online",
            "daemon_version": "1.0.0-alpha8",
            "os": "Ubuntu 24.04 LTS",
            "kernel_version": "6.8.0-31-generic",
            "arch": "x86_64",
            "docker_version": "27.1.1",
            "cgroup_driver": "systemd",
            "cgroup_version": "2",
            "storage_driver": "overlay2",
            "cpu_threads": 16,
            "memory_mb": 65536,
            "containers_running": 4,
            "containers_stopped": 1,
            "containers_total": 5,
        }])
    );
    for leaked in [
        "Secret-Node-EU-01",
        "secret-node.internal.example.net",
        "550e8400-e29b-41d4-a716-446655440000",
        "secret-admin@example.com",
        "secret-user@example.com",
        "AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA",
    ] {
        assert!(!serialized.contains(leaked), "{leaked} leaked: {serialized}");
    }

    Ok(())
}

fn dry_run() -> Application {
    app::testing::configure()
        .with_env("SKYPORT_TELEMETRY_ENABLED", "false")
        .with_env("SKYPORT_TELEMETRY_ENDPOINT", "not a url")
        .create()
}

#[laravel::test(app = dry_run)]
async fn dry_run_prints_the_json_without_sending(app: Application) {
    let http = nothing_allowed();

    let heartbeat = app.command("telemetry:report --event=heartbeat --dry-run").await;
    heartbeat.assert_successful();
    let heartbeat: Value = serde_json::from_str(heartbeat.output()).expect("the heartbeat is JSON");
    assert_eq!(heartbeat["event"], "heartbeat");
    for key in ["panel", "totals", "nodes", "errors", "instance_id", "timestamp"] {
        assert!(heartbeat.get(key).is_some(), "{key} is missing: {heartbeat}");
    }

    let install = app.command("telemetry:report --event=install --dry-run").await;
    install.assert_successful();
    let install: Value = serde_json::from_str(install.output()).expect("the install report is JSON");
    assert_eq!(install["event"], "install");
    assert_eq!(install["instance_id"], sha256(TEST_APP_KEY));

    http.assert_nothing_sent();
}

#[laravel::test(app = enabled)]
async fn unknown_events_fail(app: Application) {
    let http = nothing_allowed();

    for command in [
        "telemetry:report --event=bogus",
        "telemetry:report --event=bogus --dry-run",
    ] {
        app.command(command)
            .await
            .assert_failed()
            .assert_error_output_contains("Unknown telemetry event: bogus")
            .assert_error_output_contains("Supported events: install, heartbeat");
    }

    http.assert_nothing_sent();
}

#[laravel::test(app = enabled)]
async fn heartbeats_omit_the_instance_id_and_nodes_when_the_app_key_is_empty(_app: Application) -> laravel::Result<()> {
    Node::factory()
        .state(|node, _| node.status("online").last_seen_at(laravel::now()))
        .create()
        .await?;

    let payload = telemetry().with_app_key("").build_heartbeat_payload(&[]).await;

    assert!(!payload.contains_key("instance_id"));
    assert_eq!(payload["nodes"], json!([]));
    assert_eq!(payload["totals"]["nodes"], 1);

    Ok(())
}
