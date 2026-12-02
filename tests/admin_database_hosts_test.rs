//! Port of `tests/Feature/Admin/DatabaseHostsTest.php`.

use app::models::{DatabaseHost, Node, ServerDatabase};
use app::testing::{admin, user};
use laravel::testing::prelude::*;
use laravel::time::{SignedDuration, Timestamp};
use serde_json::json;

fn minutes_ago(minutes: i64) -> Timestamp {
    laravel::now().timestamp() - SignedDuration::from_mins(minutes)
}

fn host_form(name: &str, host: &str) -> Vec<(&'static str, String)> {
    vec![
        ("name", name.to_owned()),
        ("host", host.to_owned()),
        ("port", "3306".to_owned()),
        ("username", "skyport".to_owned()),
        ("password", "SecretPass123456".to_owned()),
    ]
}

#[laravel::test]
async fn non_admins_can_not_reach_database_hosts(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let host = DatabaseHost::factory().create().await?;
    let path = format!("/admin/databases/{}", host.id);

    app.get("/admin/databases").acting_as(&user).await.assert_forbidden();
    app.post("/admin/databases")
        .acting_as(&user)
        .form(host_form("Hack", "db.example.com"))
        .await
        .assert_forbidden();
    app.patch(&path)
        .acting_as(&user)
        .form(host_form("Hack", "db.example.com"))
        .await
        .assert_forbidden();
    app.post(format!("{path}/test"))
        .acting_as(&user)
        .await
        .assert_forbidden();
    app.delete(&path).acting_as(&user).await.assert_forbidden();
    app.delete("/admin/databases/bulk-destroy")
        .acting_as(&user)
        .json(json!({ "ids": [host.id] }))
        .await
        .assert_forbidden();

    assert!(DatabaseHost::find(host.id).await?.is_some());

    Ok(())
}

#[laravel::test]
async fn admins_see_search_and_page_through_hosts_without_passwords(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let node = Node::factory().state(|node, _| node.name("EU-1")).create().await?;
    let node_id = node.id;
    let host = DatabaseHost::factory()
        .state(move |host, _| {
            host.name("Primary MariaDB")
                .host("db1.example.com")
                .username("skyport")
                .password("TopSecretDbPassword123")
                .node_id(Some(node_id))
        })
        .create()
        .await?;
    for number in 1..=10_i64 {
        let updated_at = minutes_ago(number + 1);
        DatabaseHost::factory()
            .state(move |host, _| host.name(format!("Extra Host {number}")).updated_at(Some(updated_at)))
            .create()
            .await?;
    }
    let database_host_id = host.id;
    ServerDatabase::factory()
        .state(move |database, _| database.database_host_id(database_host_id).database("s1_shop"))
        .create()
        .await?;

    let response = app.get("/admin/databases").acting_as(&admin).await;
    response.assert_ok().assert_dont_see("TopSecretDbPassword123");
    response
        .assert_inertia()
        .component("admin/databases")
        .has_count("databaseHosts.data", 10)
        .equals("databaseHosts.total", 11)
        .equals("databaseHosts.data.0.name", "Primary MariaDB")
        .equals("databaseHosts.data.0.node.name", "EU-1")
        .equals("databaseHosts.data.0.databases_count", 1)
        .equals("databaseHosts.data.0.databases.0.database", "s1_shop")
        .has("databaseHosts.data.0.databases.0.server.name")
        .missing("databaseHosts.data.0.password")
        // EU-1 and the node of the database's server.
        .has_count("nodes", 2);

    for search in ["MariaDB", "db1.example", "EU-1"] {
        app.get(format!("/admin/databases?search={search}"))
            .acting_as(&admin)
            .await
            .assert_inertia()
            .has_count("databaseHosts.data", 1)
            .equals("databaseHosts.data.0.id", host.id)
            .equals("filters.search", search);
    }

    app.get("/admin/databases?page=2")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("databaseHosts.current_page", 2)
        .has_count("databaseHosts.data", 1);

    Ok(())
}

#[laravel::test]
async fn admins_create_and_update_hosts_keeping_a_blank_password(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let node = Node::factory().create().await?;
    let node_id = node.id.to_string();

    app.post("/admin/databases")
        .acting_as(&admin)
        .form([
            ("name", "Local MySQL"),
            ("host", "127.0.0.1"),
            ("port", "3306"),
            ("username", "skyport_admin"),
            ("password", "InitialSecret1234"),
            ("max_databases", "25"),
            ("node_id", node_id.as_str()),
        ])
        .await
        .assert_redirect()
        .assert_session_has("success", "Database host created.");

    let host = DatabaseHost::query()
        .filter(DatabaseHost::name.eq("Local MySQL"))
        .first()
        .await?
        .expect("the host should exist");
    assert_eq!(host.password.as_str(), "InitialSecret1234");
    assert_eq!(host.max_databases, Some(25));
    assert_eq!(host.node_id, Some(node.id));

    app.patch(format!("/admin/databases/{}", host.id))
        .acting_as(&admin)
        .form([
            ("name", "Local MySQL Updated"),
            ("host", "db.example.com"),
            ("port", "3307"),
            ("username", "skyport_admin"),
            ("password", ""),
            ("max_databases", ""),
            ("node_id", ""),
        ])
        .await
        .assert_redirect()
        .assert_session_has("success", "Database host updated.");

    let updated = DatabaseHost::find_or_fail(host.id).await?;
    assert_eq!(updated.name, "Local MySQL Updated");
    assert_eq!(updated.host, "db.example.com");
    assert_eq!(updated.port, 3307);
    assert_eq!(updated.password.as_str(), "InitialSecret1234");
    assert_eq!(updated.max_databases, None);
    assert_eq!(updated.node_id, None);

    // A new password replaces the stored one; its own name isn't a clash.
    app.patch(format!("/admin/databases/{}", host.id))
        .acting_as(&admin)
        .from("/admin/databases")
        .form([
            ("name", "Local MySQL Updated"),
            ("host", "db.example.com"),
            ("port", "3307"),
            ("username", "skyport_admin"),
            ("password", "RotatedSecret5678"),
        ])
        .await
        .assert_redirect_back_without_errors();
    assert_eq!(
        DatabaseHost::find_or_fail(host.id).await?.password.as_str(),
        "RotatedSecret5678"
    );

    Ok(())
}

#[laravel::test]
async fn host_forms_report_invalid_fields(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let taken = DatabaseHost::factory().create().await?;
    let other = DatabaseHost::factory().create().await?;

    app.post("/admin/databases")
        .acting_as(&admin)
        .from("/admin/databases")
        .form([
            ("name", taken.name.as_str()),
            ("host", ""),
            ("port", "70000"),
            ("username", ""),
            ("password", ""),
            ("max_databases", "-1"),
            ("node_id", "999999"),
        ])
        .await
        .assert_redirect_back_with_errors(&[
            "name",
            "host",
            "port",
            "username",
            "password",
            "max_databases",
            "node_id",
        ])
        .assert_session_has("errors.default.name.0", "That database host name is already in use.")
        .assert_session_has("errors.default.host.0", "Please enter a host address or IP.")
        .assert_session_has("errors.default.port.0", "The port must be between 1 and 65535.")
        .assert_session_has("errors.default.username.0", "Please enter a database username.")
        .assert_session_has("errors.default.password.0", "Please enter a database password.")
        .assert_session_has(
            "errors.default.max_databases.0",
            "The maximum database limit must be 0 or greater.",
        )
        .assert_session_has("errors.default.node_id.0", "Please choose a valid node.");

    app.post("/admin/databases")
        .acting_as(&admin)
        .from("/admin/databases")
        .form([
            ("name", ""),
            ("host", "db.example.com"),
            ("port", "0"),
            ("username", "u"),
            ("password", "p"),
        ])
        .await
        .assert_redirect_back_with_errors(&["name", "port"])
        .assert_session_has("errors.default.name.0", "Please enter a database host name.");

    app.patch(format!("/admin/databases/{}", other.id))
        .acting_as(&admin)
        .from("/admin/databases")
        .form([
            ("name", taken.name.as_str()),
            ("host", "db.example.com"),
            ("port", "3306"),
            ("username", "u"),
        ])
        .await
        .assert_redirect_back_with_errors(&["name"])
        .assert_session_has("errors.default.name.0", "That database host name is already in use.");

    app.patch("/admin/databases/999999")
        .acting_as(&admin)
        .form([
            ("name", "Ghost"),
            ("host", "db.example.com"),
            ("port", "3306"),
            ("username", "u"),
        ])
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn hosts_reject_ssrf_and_malformed_addresses(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    for bad_host in [
        "169.254.169.254",
        "metadata.google.internal",
        "db.example.com:3306/foo",
        "0.0.0.0",
    ] {
        app.post("/admin/databases")
            .acting_as(&admin)
            .from("/admin/databases")
            .form(host_form("Bad Host", bad_host))
            .await
            .assert_redirect_back_with_errors(&["host"])
            .assert_session_has(
                "errors.default.host.0",
                "The host must be a valid hostname or IPv4 address without scheme, port, or path.",
            );
    }

    assert!(
        DatabaseHost::query()
            .filter(DatabaseHost::name.eq("Bad Host"))
            .first()
            .await?
            .is_none()
    );

    Ok(())
}

#[laravel::test]
async fn a_failed_connection_test_is_an_error_on_host(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    // Nothing listens on port 1, so the connection is refused straight away.
    let host = DatabaseHost::factory().state(|host, _| host.port(1)).create().await?;

    let response = app
        .post(format!("/admin/databases/{}/test", host.id))
        .acting_as(&admin)
        .from("/admin/databases")
        .await;
    response.assert_redirect_back_with_errors(&["host"]);
    let message = response
        .session("errors.default.host.0")
        .and_then(|message| message.as_str())
        .unwrap_or_default()
        .to_owned();
    assert!(!message.is_empty());
    assert!(!message.contains(host.password.as_str()), "{message}");

    app.post("/admin/databases/999999/test")
        .acting_as(&admin)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn hosts_with_server_databases_can_not_be_deleted(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let host = DatabaseHost::factory().create().await?;
    let host_id = host.id;
    let database = ServerDatabase::factory()
        .state(move |database, _| database.database_host_id(host_id))
        .create()
        .await?;

    app.delete(format!("/admin/databases/{}", host.id))
        .acting_as(&admin)
        .from("/admin/databases")
        .await
        .assert_redirect_back_with_errors(&["host"])
        .assert_session_has(
            "errors.default.host.0",
            "Cannot delete a database host that still has active server databases.",
        );
    app.delete("/admin/databases/bulk-destroy")
        .acting_as(&admin)
        .from("/admin/databases")
        .form([("ids[]", host.id.to_string())])
        .await
        .assert_redirect_back_with_errors(&["host"])
        .assert_session_has(
            "errors.default.host.0",
            "Cannot delete database hosts that still have active server databases.",
        );
    assert!(DatabaseHost::find(host.id).await?.is_some());

    database.delete().await?;

    app.delete(format!("/admin/databases/{}", host.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("success", "Database host deleted.");
    assert!(DatabaseHost::find(host.id).await?.is_none());
    app.delete(format!("/admin/databases/{}", host.id))
        .acting_as(&admin)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn admins_can_bulk_delete_unused_hosts(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let hosts = DatabaseHost::factory().count(2).create().await?;
    let ids: Vec<i64> = hosts.iter().map(|host| host.id).collect();

    app.delete("/admin/databases/bulk-destroy")
        .acting_as(&admin)
        .from("/admin/databases")
        .json(json!({ "ids": [ids[0], ids[1], ids[0]] }))
        .await
        .assert_session_has("success", "2 database hosts deleted.");
    assert_eq!(
        DatabaseHost::query()
            .filter(DatabaseHost::id.is_in(&ids))
            .count()
            .await?,
        0
    );

    app.delete("/admin/databases/bulk-destroy")
        .acting_as(&admin)
        .json(json!({ "ids": [999_999] }))
        .await
        .assert_invalid(&["ids.0"]);

    Ok(())
}
