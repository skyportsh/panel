//! The Client API's server backups and databases: listings, every action and its daemon or
//! provisioner call, validation errors, daemon failures, and key, scope and subuser denials.
//! Includes the port of `database password is only returned when both api key and user hold
//! database.view_password` (`ClientApiPermissionsTest.php`).

mod api_support;
mod client_support;

use api_support::*;
use app::models::{Backup, DatabaseHost, Server, ServerDatabase, User};
use app::testing::fake_daemon;
use client_support::*;
use laravel::http::Method;
use laravel::http::client;
use laravel::model::update;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::json;

const BACKUPS_URL: &str = "node.example.com:2800/api/daemon/servers/*/backups";

async fn backup(f: &Fixture, name: &str, status: &str) -> laravel::Result<Backup> {
    let (server_id, name, status) = (f.server.id, name.to_owned(), status.to_owned());
    Backup::factory()
        .state(move |backup, _| backup.server_id(server_id).name(name.clone()).status(status.clone()))
        .create()
        .await
}

async fn host_on(f: &Fixture, name: &str, max: Option<i64>) -> laravel::Result<DatabaseHost> {
    let (node_id, name) = (f.node.id, name.to_owned());
    DatabaseHost::factory()
        .state(move |host, _| {
            host.name(name.clone())
                .host("db.example.com")
                .port(3306)
                .username("skyport_root")
                .node_id(Some(node_id))
                .max_databases(max)
        })
        .create()
        .await
}

async fn database_on(
    server: &Server,
    host: &DatabaseHost,
    name: &str,
    password: &str,
) -> laravel::Result<ServerDatabase> {
    let (server_id, host_id, name, password) = (server.id, host.id, name.to_owned(), password.to_owned());
    ServerDatabase::factory()
        .state(move |database, _| {
            database
                .server_id(server_id)
                .database_host_id(host_id)
                .name(name.clone())
                .database(format!("s{server_id}_{name}"))
                .username(format!("u{server_id}_{name}"))
                .password(password.clone())
        })
        .create()
        .await
}

// ---------------------------------------------------------------- backups

#[laravel::test]
async fn backups_are_listed_newest_first_filtered_by_status_with_the_backup_limit(
    app: Application,
) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let older = backup(&f, "older", "completed").await?;
    let newer = backup(&f, "newer", "failed").await?;
    let other = foreign_fixture().await?;
    Backup::factory()
        .state({
            let id = other.server.id;
            move |backup, _| backup.server_id(id)
        })
        .create()
        .await?;

    app.get(api(&f, "/backups"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("object", "list")
        .assert_json_count_at("data", 2)
        .assert_json_path("data.0.object", "backup")
        .assert_json_path("data.0.attributes.id", newer.id)
        .assert_json_path("data.0.attributes.name", "newer")
        .assert_json_path("data.0.attributes.status", "failed")
        .assert_json_path("data.0.attributes.server_id", f.server.id)
        .assert_json_path("data.0.attributes.uuid", newer.uuid.to_string())
        .assert_json_path("data.1.attributes.id", older.id)
        .assert_json_path("meta.backup_limit", 3)
        .assert_json_path("meta.pagination.mode", "offset")
        .assert_json_path("meta.pagination.total", 2);

    app.get(api(&f, "/backups?status=completed"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", older.id);

    Ok(())
}

#[laravel::test]
async fn creating_a_backup_records_it_and_asks_the_daemon(app: Application) -> laravel::Result<()> {
    let http = fake_daemon().with(BACKUPS_URL, ok());
    let (f, token) = api_fixture().await?;

    let response = app
        .post(api(&f, "/backups"))
        .token(&token)
        .json(json!({ "name": "Pre-upgrade" }))
        .await;
    response
        .assert_created()
        .assert_json_path("object", "backup")
        .assert_json_path("attributes.name", "Pre-upgrade")
        .assert_json_path("attributes.status", "creating")
        .assert_json_path("attributes.size_bytes", 0)
        .assert_json_path("attributes.completed_at", serde_json::Value::Null);
    let id = response.json()["attributes"]["id"].as_i64().unwrap();
    let stored = Backup::find_or_fail(id).await?;
    assert_eq!(stored.server_id, f.server.id);
    http.assert_sent(|request| {
        request.method() == Method::POST
            && request.url()
                == format!(
                    "https://node.example.com:2800/api/daemon/servers/{}/backups",
                    f.server.id
                )
            && request.data()["action"] == "create"
            && request.data()["backup_id"] == id
            && request.data()["backup_uuid"] == stored.uuid.to_string()
            && request.data()["backup_name"] == "Pre-upgrade"
    });

    Ok(())
}

#[laravel::test]
async fn backup_creation_validates_the_name_and_the_limit(app: Application) -> laravel::Result<()> {
    let http = fake_daemon().with(BACKUPS_URL, ok());
    let (f, token) = api_fixture().await?;

    app.post(api(&f, "/backups"))
        .token(&token)
        .json(json!({}))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.code", "ValidationException")
        .assert_json_path("errors.0.source.field", "name");
    app.post(api(&f, "/backups"))
        .token(&token)
        .json(json!({ "name": "x".repeat(256) }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "name");

    for name in ["a", "b", "c"] {
        backup(&f, name, "completed").await?;
    }
    app.post(api(&f, "/backups"))
        .token(&token)
        .json(json!({ "name": "fourth" }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "name")
        .assert_json_path("errors.0.detail", "You have reached the backup limit of 3.");
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn a_backup_is_shown_restored_and_deleted(app: Application) -> laravel::Result<()> {
    let http = fake_daemon().with(BACKUPS_URL, ok());
    let (f, token) = api_fixture().await?;
    let done = backup(&f, "nightly", "completed").await?;

    app.get(api(&f, &format!("/backups/{}", done.id)))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("attributes.id", done.id)
        .assert_json_path("attributes.name", "nightly");

    app.post(api(&f, &format!("/backups/{}/restore", done.id)))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("object", "backup")
        .assert_json_path("attributes.status", "restoring");
    assert_eq!(Backup::find_or_fail(done.id).await?.status, "restoring");
    http.assert_sent(|request| request.data()["action"] == "restore" && request.data()["backup_id"] == done.id);

    // Restoring again (not completed) and deleting while restoring are refused.
    app.post(api(&f, &format!("/backups/{}/restore", done.id)))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path("message", "This backup is not in a completed state.")
        .assert_json_path("errors.0.code", "HttpException")
        .assert_json_path("errors.0.status", "422")
        .assert_json_path("errors.0.detail", "This backup is not in a completed state.");
    app.delete(api(&f, &format!("/backups/{}", done.id)))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path(
            "errors.0.detail",
            "Cannot delete a backup while it is being created or restored.",
        );

    // A stalled restore can be deleted.
    app.travel(31.minutes());
    app.delete(api(&f, &format!("/backups/{}", done.id)))
        .token(&token)
        .await
        .assert_no_content();
    assert!(Backup::find(done.id).await?.is_none());
    http.assert_sent(|request| request.data()["action"] == "delete" && request.data()["backup_id"] == done.id);

    Ok(())
}

#[laravel::test]
async fn backups_stream_from_the_daemon_as_gzip_downloads(app: Application) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let done = backup(&f, "nightly", "completed").await?;
    let http = fake_daemon().with(
        &format!("{}*", server_url(&f, &format!("/backups/{}/download", done.uuid))),
        client::response().body("archive-bytes"),
    );

    let response = app
        .get(api(&f, &format!("/backups/{}/download", done.id)))
        .token(&token)
        .await;
    response
        .assert_ok()
        .assert_download("nightly.tar.gz")
        .assert_header("content-type", "application/gzip")
        .assert_header("x-content-type-options", "nosniff");
    assert_eq!(response.text(), "archive-bytes");
    http.assert_sent(|request| {
        request.method() == Method::GET
            && request.url().contains(&format!("/backups/{}/download?", done.uuid))
            && request.url().contains(&format!("uuid={NODE_UUID}"))
            && request.url().contains("protocol_version=3")
    });

    Ok(())
}

#[laravel::test]
async fn backup_downloads_need_a_completed_backup_and_a_working_daemon(app: Application) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let creating = backup(&f, "busy", "creating").await?;
    let done = backup(&f, "nightly", "completed").await?;
    let pattern = format!("{}*", server_url(&f, &format!("/backups/{}/download", done.uuid)));

    let http = fake_daemon();
    app.get(api(&f, &format!("/backups/{}/download", creating.id)))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.detail", "This backup is not ready for download.");
    http.assert_nothing_sent();

    let _http = fake_daemon().with(&pattern, client::response().status(404));
    app.get(api(&f, &format!("/backups/{}/download", done.id)))
        .token(&token)
        .await
        .assert_status(502)
        .assert_json_path("errors.0.code", "DaemonUnavailable")
        .assert_json_path("errors.0.detail", "Could not download the backup from the daemon.");

    let _http = fake_daemon().with(&pattern, client::failed_connection());
    app.get(api(&f, &format!("/backups/{}/download", done.id)))
        .token(&token)
        .await
        .assert_status(502)
        .assert_json_path("errors.0.detail", "Could not connect to the daemon.");

    Ok(())
}

#[laravel::test]
async fn backup_endpoints_deny_keys_scopes_and_subusers_without_the_permission(
    app: Application,
) -> laravel::Result<()> {
    let http = fake_daemon().with(BACKUPS_URL, ok());
    let (f, _) = api_fixture().await?;
    let done = backup(&f, "nightly", "completed").await?;
    let endpoints = [
        (Method::GET, "/backups".to_owned(), "backup.read"),
        (Method::POST, "/backups".to_owned(), "backup.create"),
        (Method::GET, format!("/backups/{}", done.id), "backup.read"),
        (Method::GET, format!("/backups/{}/download", done.id), "backup.download"),
        (Method::POST, format!("/backups/{}/restore", done.id), "backup.restore"),
        (Method::DELETE, format!("/backups/{}", done.id), "backup.delete"),
    ];

    // A key without the permission is stopped by the route.
    let files_only = issue(&f.owner, &["file.read"], None).await?;
    for (method, path, permission) in &endpoints {
        app.request(method.clone(), api(&f, path))
            .token(&files_only)
            .json(json!({ "name": "x" }))
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", key_lacks(permission));
    }

    // A key scoped to another server.
    let other = sibling(&f, "Other", 25570).await?;
    let scoped = issue(&f.owner, &["backup.*"], Some(vec![other.id])).await?;
    // A subuser without backup permissions, with a full key.
    let teammate = User::factory().create().await?;
    share(&f.server, &teammate, &["file.read"]).await?;
    let teammate_token = issue(&teammate, &["*"], None).await?;
    for (method, path, _) in &endpoints {
        app.request(method.clone(), api(&f, path))
            .token(&scoped)
            .json(json!({ "name": "x" }))
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", NOT_SCOPED);
        app.request(method.clone(), api(&f, path))
            .token(&teammate_token)
            .json(json!({ "name": "x" }))
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", USER_DENIED);
    }
    // The subuser's denial comes before validation.
    app.post(api(&f, "/backups"))
        .token(&teammate_token)
        .json(json!({}))
        .await
        .assert_forbidden();

    http.assert_nothing_sent();
    assert_eq!(Backup::find_or_fail(done.id).await?.status, "completed");

    // A subuser holding the permissions may use them.
    let reader = User::factory().create().await?;
    share(&f.server, &reader, &["backup.read"]).await?;
    let reader_token = issue(&reader, &["backup.read"], None).await?;
    app.get(api(&f, "/backups"))
        .token(&reader_token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 1);

    Ok(())
}

// ---------------------------------------------------------------- databases

#[laravel::test]
async fn database_password_is_only_returned_when_both_api_key_and_user_hold_database_view_password(
    app: Application,
) -> laravel::Result<()> {
    let (f, _) = api_fixture().await?;
    let host = host_on(&f, "Primary Host", None).await?;
    database_on(&f.server, &host, "testdb", "TopSecretDbPass!1").await?;

    let without = issue(&f.owner, &["database.read"], None).await?;
    app.get(api(&f, "/databases"))
        .token(&without)
        .await
        .assert_ok()
        .assert_json_path("meta.can_view_password", false)
        .assert_json_path("data.0.attributes.password", serde_json::Value::Null);

    let with = issue(&f.owner, &["database.read", "database.view_password"], None).await?;
    app.get(api(&f, "/databases"))
        .token(&with)
        .await
        .assert_ok()
        .assert_json_path("meta.can_view_password", true)
        .assert_json_path("data.0.attributes.password", "TopSecretDbPass!1");

    // A subuser whose own permissions lack it never sees it, whatever the key holds.
    let teammate = User::factory().create().await?;
    share(&f.server, &teammate, &["database.read"]).await?;
    let teammate_token = issue(&teammate, &["*"], None).await?;
    app.get(api(&f, "/databases"))
        .token(&teammate_token)
        .await
        .assert_ok()
        .assert_json_path("meta.can_view_password", false)
        .assert_json_path("data.0.attributes.password", serde_json::Value::Null);

    Ok(())
}

#[laravel::test]
async fn databases_are_listed_oldest_first_with_their_host_and_limit(app: Application) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let host = host_on(&f, "Primary Host", None).await?;
    let first = database_on(&f.server, &host, "economy", "pw-one").await?;
    let second = database_on(&f.server, &host, "stats", "pw-two").await?;

    app.get(api(&f, "/databases"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 2)
        .assert_json_path("data.0.object", "server_database")
        .assert_json_path("data.0.attributes.id", first.id)
        .assert_json_path("data.0.attributes.server_id", f.server.id)
        .assert_json_path("data.0.attributes.database_host_id", host.id)
        .assert_json_path("data.0.attributes.name", "economy")
        .assert_json_path("data.0.attributes.database", format!("s{}_economy", f.server.id))
        .assert_json_path("data.0.attributes.username", first.username.clone())
        .assert_json_path("data.0.attributes.password", "pw-one")
        .assert_json_path("data.0.attributes.host.id", host.id)
        .assert_json_path("data.0.attributes.host.name", "Primary Host")
        .assert_json_path("data.0.attributes.host.host", "db.example.com")
        .assert_json_path("data.0.attributes.host.port", 3306)
        .assert_json_path("data.1.attributes.id", second.id)
        .assert_json_path("meta.database_limit", 3)
        .assert_json_path("meta.pagination.total", 2);

    Ok(())
}

#[laravel::test]
async fn database_hosts_are_the_global_and_node_hosts_with_their_usage(app: Application) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let node_host = host_on(&f, "Beta Node Host", Some(1)).await?;
    database_on(&f.server, &node_host, "economy", "pw").await?;
    let global = DatabaseHost::factory()
        .state(|host, _| {
            host.name("Alpha Global")
                .node_id(None::<i64>)
                .max_databases(None::<i64>)
        })
        .create()
        .await?;
    let elsewhere = foreign_fixture().await?;
    let elsewhere_node = elsewhere.node.id;
    DatabaseHost::factory()
        .state(move |host, _| host.name("Gamma Elsewhere").node_id(Some(elsewhere_node)))
        .create()
        .await?;

    app.get(api(&f, "/databases/hosts"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 2)
        .assert_json_path("meta.pagination.mode", "collection")
        .assert_json_path("data.0.object", "database_host")
        .assert_json_path("data.0.attributes.id", global.id)
        .assert_json_path("data.0.attributes.node_id", serde_json::Value::Null)
        .assert_json_path("data.0.attributes.databases_count", 0)
        .assert_json_path("data.0.attributes.has_capacity", true)
        .assert_json_path("data.1.attributes.id", node_host.id)
        .assert_json_path("data.1.attributes.name", "Beta Node Host")
        .assert_json_path("data.1.attributes.host", "db.example.com")
        .assert_json_path("data.1.attributes.port", 3306)
        .assert_json_path("data.1.attributes.max_databases", 1)
        .assert_json_path("data.1.attributes.node_id", f.node.id)
        .assert_json_path("data.1.attributes.databases_count", 1)
        .assert_json_path("data.1.attributes.has_capacity", false)
        .assert_json_missing_path("data.1.attributes.username")
        .assert_json_missing_path("data.1.attributes.created_at");

    Ok(())
}

#[laravel::test(app = with_fake_provisioner)]
async fn creating_a_database_trims_its_name_defaults_the_remote_and_provisions_it(
    app: Application,
) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let host = host_on(&f, "Primary Host", None).await?;
    let reader = issue(&f.owner, &["database.create", "database.read"], None).await?;

    let response = app
        .post(api(&f, "/databases"))
        .token(&reader)
        .json(json!({ "database": "  economy ", "remote": "  ", "database_host_id": host.id }))
        .await;
    response
        .assert_created()
        .assert_json_path("object", "server_database")
        .assert_json_path("attributes.name", "economy")
        .assert_json_path("attributes.database", format!("s{}_economy", f.server.id))
        .assert_json_path("attributes.remote", "%")
        .assert_json_path("attributes.password", serde_json::Value::Null)
        .assert_json_path("attributes.host.id", host.id);
    let id = response.json()["attributes"]["id"].as_i64().unwrap();
    let stored = ServerDatabase::find_or_fail(id).await?;
    assert_eq!(stored.remote, "%");
    let calls = provisioner().await?.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].operation, "create");
    assert_eq!(calls[0].database.as_deref(), Some(stored.database.as_str()));
    assert_eq!(calls[0].remote.as_deref(), Some("%"));

    // With the full key the new password is shown.
    let response = app
        .post(api(&f, "/databases"))
        .token(&token)
        .json(json!({ "database": "stats", "remote": " 10.0.0.% ", "database_host_id": host.id }))
        .await;
    response
        .assert_created()
        .assert_json_path("attributes.remote", "10.0.0.%");
    let password = response.json()["attributes"]["password"].as_str().unwrap().to_owned();
    assert_eq!(
        provisioner().await?.calls()[1].password.as_deref(),
        Some(password.as_str())
    );

    Ok(())
}

#[laravel::test(app = with_fake_provisioner)]
async fn database_creation_validates_its_input_and_the_limits(app: Application) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let host = host_on(&f, "Primary Host", None).await?;

    for (body, field, detail) in [
        (
            json!({ "remote": "%", "database_host_id": host.id }),
            "database",
            "Please enter a database name.",
        ),
        (
            json!({ "database": "bad name!", "database_host_id": host.id }),
            "database",
            "The database name may only contain letters, numbers, and underscores.",
        ),
        (
            json!({ "database": "a".repeat(49), "database_host_id": host.id }),
            "database",
            "The database name may not exceed 48 characters.",
        ),
        (
            json!({ "database": "ok", "remote": "bad host!", "database_host_id": host.id }),
            "remote",
            "The allowed connections host contains invalid characters.",
        ),
        (
            json!({ "database": "ok", "remote": "10..0.1", "database_host_id": host.id }),
            "remote",
            "The allowed connections host cannot contain consecutive dots.",
        ),
        (
            json!({ "database": "ok" }),
            "database_host_id",
            "Please select a database host.",
        ),
        (
            json!({ "database": "ok", "database_host_id": 999999 }),
            "database_host_id",
            "Please select a valid database host.",
        ),
    ] {
        app.post(api(&f, "/databases"))
            .token(&token)
            .json(body)
            .await
            .assert_unprocessable()
            .assert_json_path("errors.0.code", "ValidationException")
            .assert_json_path("errors.0.source.field", field)
            .assert_json_path("errors.0.detail", detail);
    }

    // A host on another node isn't available to the server.
    let elsewhere = foreign_fixture().await?;
    let elsewhere_node = elsewhere.node.id;
    let foreign_host = DatabaseHost::factory()
        .state(move |host, _| host.node_id(Some(elsewhere_node)))
        .create()
        .await?;
    app.post(api(&f, "/databases"))
        .token(&token)
        .json(json!({ "database": "ok", "database_host_id": foreign_host.id }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "database_host_id")
        .assert_json_path(
            "errors.0.detail",
            "The selected database host is not available for this server.",
        );

    // The server's database limit.
    let mut server = f.server.clone();
    update!(server { database_limit: 0 }).await?;
    app.post(api(&f, "/databases"))
        .token(&token)
        .json(json!({ "database": "ok", "database_host_id": host.id }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.detail", "Databases are disabled for this server.");
    assert!(provisioner().await?.calls().is_empty());

    Ok(())
}

#[laravel::test(app = with_fake_provisioner)]
async fn a_failed_provisioning_removes_the_record(app: Application) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let host = host_on(&f, "Primary Host", None).await?;
    provisioner().await?.fail("create", "access denied");

    app.post(api(&f, "/databases"))
        .token(&token)
        .json(json!({ "database": "economy", "database_host_id": host.id }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "database")
        .assert_json_path(
            "errors.0.detail",
            "Could not create the database on the host. Please contact an administrator.",
        );
    assert_eq!(
        ServerDatabase::query()
            .filter(ServerDatabase::server_id.eq(f.server.id))
            .count()
            .await?,
        0
    );

    Ok(())
}

#[laravel::test(app = with_fake_provisioner)]
async fn database_passwords_are_rotated_and_databases_dropped(app: Application) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let host = host_on(&f, "Primary Host", None).await?;
    let database = database_on(&f.server, &host, "economy", "old-password").await?;

    let response = app
        .post(api(&f, &format!("/databases/{}/rotate-password", database.id)))
        .token(&token)
        .await;
    response
        .assert_ok()
        .assert_json_path("object", "server_database")
        .assert_json_path("attributes.id", database.id)
        .assert_json_path("attributes.host.id", host.id);
    let password = response.json()["attributes"]["password"].as_str().unwrap().to_owned();
    assert_ne!(password, "old-password");
    let stored = ServerDatabase::find_or_fail(database.id).await?;
    assert_eq!(stored.password.clone().into_inner(), password);
    assert_eq!(provisioner().await?.calls()[0].operation, "rotate");

    // A rotation the host refuses keeps the old password.
    provisioner().await?.fail("rotate", "nope");
    app.post(api(&f, &format!("/databases/{}/rotate-password", database.id)))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path(
            "errors.0.detail",
            "Could not rotate the database password. Please contact an administrator.",
        );
    assert_eq!(
        ServerDatabase::find_or_fail(database.id).await?.password.into_inner(),
        password
    );

    app.delete(api(&f, &format!("/databases/{}", database.id)))
        .token(&token)
        .await
        .assert_no_content();
    assert!(ServerDatabase::find(database.id).await?.is_none());
    let calls = provisioner().await?.calls();
    assert_eq!(calls.last().unwrap().operation, "drop");

    Ok(())
}

#[laravel::test(app = with_fake_provisioner)]
async fn database_endpoints_deny_keys_scopes_and_subusers_without_the_permission(
    app: Application,
) -> laravel::Result<()> {
    let (f, _) = api_fixture().await?;
    let host = host_on(&f, "Primary Host", None).await?;
    let database = database_on(&f.server, &host, "economy", "pw").await?;
    let endpoints = [
        (Method::GET, "/databases".to_owned(), "database.read"),
        (Method::GET, "/databases/hosts".to_owned(), "database.read"),
        (Method::POST, "/databases".to_owned(), "database.create"),
        (
            Method::POST,
            format!("/databases/{}/rotate-password", database.id),
            "database.update",
        ),
        (Method::DELETE, format!("/databases/{}", database.id), "database.delete"),
    ];
    let body = json!({ "database": "fresh", "database_host_id": host.id });

    let files_only = issue(&f.owner, &["file.read"], None).await?;
    let other = sibling(&f, "Other", 25570).await?;
    let scoped = issue(&f.owner, &["database.*"], Some(vec![other.id])).await?;
    let teammate = User::factory().create().await?;
    share(&f.server, &teammate, &["file.read"]).await?;
    let teammate_token = issue(&teammate, &["*"], None).await?;
    for (method, path, permission) in &endpoints {
        app.request(method.clone(), api(&f, path))
            .token(&files_only)
            .json(body.clone())
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", key_lacks(permission));
        // The store form request answers with its own message.
        let (scoped_detail, user_detail) = if path == "/databases" && *method == Method::POST {
            (UNAUTHORIZED, UNAUTHORIZED)
        } else {
            (NOT_SCOPED, USER_DENIED)
        };
        app.request(method.clone(), api(&f, path))
            .token(&scoped)
            .json(body.clone())
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", scoped_detail);
        app.request(method.clone(), api(&f, path))
            .token(&teammate_token)
            .json(body.clone())
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", user_detail);
    }
    // Invalid input from someone who may not create is a 403, not a 422.
    app.post(api(&f, "/databases"))
        .token(&teammate_token)
        .json(json!({ "database": "bad name!" }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "AuthorizationException");

    assert!(provisioner().await?.calls().is_empty());
    assert!(ServerDatabase::find(database.id).await?.is_some());

    Ok(())
}
