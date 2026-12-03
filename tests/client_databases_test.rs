//! Ports of `ServerDatabasesTest` (area B); the admin server-creation and cleanup cases belong to
//! area A.

mod client_support;

use app::models::{DatabaseHost, Node, Server, ServerDatabase, User};
use app::services::database_provisioner::FakeDatabaseProvisioner;
use client_support::*;
use laravel::Application;
use laravel::container::Inject;
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::json;

fn with_fake_provisioner() -> Application {
    app::testing::configure()
        .with_services(|app| {
            FakeDatabaseProvisioner::register(app);
        })
        .create()
}

async fn provisioner() -> laravel::Result<Inject<FakeDatabaseProvisioner>> {
    laravel::resolve::<FakeDatabaseProvisioner>().await
}

/// The fixture with `limit` databases and a host on its node.
async fn database_fixture(limit: i64) -> laravel::Result<(Fixture, DatabaseHost)> {
    let f = fixture_with_status("running").await?;
    let mut server = f.server.clone();
    update!(server { database_limit: limit }).await?;
    let node_id = f.node.id;
    let host = DatabaseHost::factory()
        .state(move |host, _| {
            host.name("Primary Host")
                .host("db.example.com")
                .port(3306)
                .username("skyport_root")
                .password("HostRootSecret1234")
                .node_id(Some(node_id))
        })
        .create()
        .await?;
    Ok((Fixture { server, ..f }, host))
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
                .password(password.clone())
        })
        .create()
        .await
}

async fn count_for(server: &Server) -> laravel::Result<u64> {
    ServerDatabase::query()
        .filter(ServerDatabase::server_id.eq(server.id))
        .count()
        .await
}

fn url(f: &Fixture, path: &str) -> String {
    format!("/server/{}/databases{path}", f.server.id)
}

fn new_database(name: &str, remote: &str, host: &DatabaseHost) -> serde_json::Value {
    json!({ "database": name, "remote": remote, "database_host_id": host.id })
}

#[laravel::test(app = with_fake_provisioner)]
async fn server_owner_can_view_databases_page_and_non_members_are_forbidden(app: Application) -> laravel::Result<()> {
    let (f, host) = database_fixture(2).await?;
    let stranger = app::testing::user().await?;
    database_on(&f.server, &host, "core", "SecretDatabasePassword99").await?;
    let other_node = Node::factory().create().await?;
    let other_node_id = other_node.id;
    DatabaseHost::factory()
        .state(move |host, _| host.node_id(Some(other_node_id)))
        .create()
        .await?;
    DatabaseHost::factory()
        .state(|host, _| host.name("Zeta Shared").max_databases(Some(0)))
        .create()
        .await?;

    app.get(url(&f, "")).acting_as(&stranger).await.assert_status(403);

    let response = app.get(url(&f, "")).acting_as(&f.owner).await;
    response
        .assert_ok()
        .assert_inertia()
        .component("server/databases")
        .equals("server.database_limit", 2)
        .equals("server.node_id", f.node.id)
        .equals("canViewPassword", true)
        .has_count("hosts", 2)
        .equals(
            "hosts.0",
            json!({
                "id": host.id, "name": "Primary Host", "host": "db.example.com", "port": 3306,
                "max_databases": null, "databases_count": 1, "has_capacity": true,
            }),
        )
        .equals("hosts.1.has_capacity", false)
        .has_count("databases", 1)
        .equals("databases.0.password", "SecretDatabasePassword99")
        .equals(
            "databases.0.host",
            json!({ "id": host.id, "name": "Primary Host", "host": "db.example.com", "port": 3306 }),
        );
    assert!(!response.text().contains("HostRootSecret1234"));
    assert!(!response.text().contains("skyport_root"));

    Ok(())
}

#[laravel::test(app = with_fake_provisioner)]
async fn server_owner_can_create_database_within_limit_and_cannot_exceed_quota(
    app: Application,
) -> laravel::Result<()> {
    let (f, host) = database_fixture(1).await?;

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(new_database("players", "10.0.0.%", &host))
        .await
        .assert_redirect()
        .assert_session_has("success", "Database created.");

    let created = ServerDatabase::first_where(ServerDatabase::server_id.eq(f.server.id))
        .await?
        .expect("created");
    assert_eq!(created.name, "players");
    assert_eq!(created.database, format!("s{}_players", f.server.id));
    assert_eq!(created.remote, "10.0.0.%");
    assert!(created.username.starts_with(&format!("u{}_", f.server.id)));

    let calls = provisioner().await?.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].operation, "create");
    assert_eq!(calls[0].host_id, host.id);
    assert_eq!(calls[0].database.as_deref(), Some(created.database.as_str()));
    assert_eq!(calls[0].password.as_ref().map(String::len), Some(24));
    assert_eq!(
        calls[0].password.as_deref(),
        Some(created.password.clone().into_inner().as_str())
    );

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(new_database("second_db", "%", &host))
        .await
        .assert_status(422)
        .assert_json_path("errors.database.0", "You have reached the database limit of 1.");
    assert_eq!(count_for(&f.server).await?, 1);
    assert_eq!(provisioner().await?.calls().len(), 1);

    Ok(())
}

#[laravel::test(app = with_fake_provisioner)]
async fn blank_remotes_mean_any_host_and_names_are_trimmed(app: Application) -> laravel::Result<()> {
    let (f, host) = database_fixture(3).await?;

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(json!({ "database": "anywhere", "database_host_id": host.id }))
        .await
        .assert_session_has("success", "Database created.");
    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(new_database("anywhere", "%", &host))
        .await
        .assert_status(422)
        .assert_json_path(
            "errors.database.0",
            "A database with that name already exists on the selected host.",
        );

    let created = ServerDatabase::first_where(ServerDatabase::server_id.eq(f.server.id))
        .await?
        .expect("created");
    assert_eq!(created.remote, "%");

    Ok(())
}

#[laravel::test(app = with_fake_provisioner)]
async fn databases_are_blocked_when_the_server_limit_is_0(app: Application) -> laravel::Result<()> {
    let (f, host) = database_fixture(0).await?;
    let creator = subuser(&f, &["database.read", "database.create"]).await?;

    for user in [&f.owner, &creator] {
        app.post(url(&f, ""))
            .acting_as(user)
            .json(new_database("blocked", "%", &host))
            .await
            .assert_status(422)
            .assert_json_path("errors.database.0", "Databases are disabled for this server.");
    }
    assert_eq!(count_for(&f.server).await?, 0);
    assert!(provisioner().await?.calls().is_empty());

    Ok(())
}

#[laravel::test(app = with_fake_provisioner)]
async fn cannot_create_database_on_host_assigned_to_another_node_or_full_host(app: Application) -> laravel::Result<()> {
    let (f, _) = database_fixture(3).await?;
    let other_node = Node::factory().create().await?;
    let other_node_id = other_node.id;
    let elsewhere = DatabaseHost::factory()
        .state(move |host, _| host.node_id(Some(other_node_id)))
        .create()
        .await?;
    let full = DatabaseHost::factory()
        .state(|host, _| host.max_databases(Some(1)))
        .create()
        .await?;
    let full_id = full.id;
    ServerDatabase::factory()
        .state(move |database, _| database.database_host_id(full_id))
        .create()
        .await?;

    for (host, message) in [
        (
            &elsewhere,
            "The selected database host is not available for this server.",
        ),
        (
            &full,
            "The selected database host has reached its maximum database capacity.",
        ),
    ] {
        app.post(url(&f, ""))
            .acting_as(&f.owner)
            .json(new_database("db", "%", host))
            .await
            .assert_status(422)
            .assert_json_path("errors.database_host_id.0", message);
    }
    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(json!({ "database": "db", "database_host_id": 999_999 }))
        .await
        .assert_json_path("errors.database_host_id.0", "Please select a valid database host.");
    assert!(provisioner().await?.calls().is_empty());

    Ok(())
}

#[laravel::test(app = with_fake_provisioner)]
async fn validates_database_name_and_remote_host(app: Application) -> laravel::Result<()> {
    let (f, host) = database_fixture(2).await?;

    for (body, field, message) in [
        (
            new_database("invalid-name!", "%", &host),
            "database",
            "The database name may only contain letters, numbers, and underscores.",
        ),
        (
            new_database(&"a".repeat(49), "%", &host),
            "database",
            "The database name may not exceed 48 characters.",
        ),
        (
            json!({ "remote": "%", "database_host_id": host.id }),
            "database",
            "Please enter a database name.",
        ),
        (
            new_database("valid_name", "bad'remote", &host),
            "remote",
            "The allowed connections host contains invalid characters.",
        ),
        (
            new_database("valid_name", "10..0.1", &host),
            "remote",
            "The allowed connections host cannot contain consecutive dots.",
        ),
        (
            json!({ "database": "valid_name" }),
            "database_host_id",
            "Please select a database host.",
        ),
    ] {
        app.post(url(&f, ""))
            .acting_as(&f.owner)
            .json(body)
            .await
            .assert_status(422)
            .assert_json_path(&format!("errors.{field}.0"), message);
    }
    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(new_database(&"a".repeat(48), "%", &host))
        .await
        .assert_status(302);
    assert_eq!(provisioner().await?.calls().len(), 1);

    Ok(())
}

#[laravel::test(app = with_fake_provisioner)]
async fn rolls_back_the_row_when_the_provisioner_fails_without_leaking_details(
    app: Application,
) -> laravel::Result<()> {
    let (f, host) = database_fixture(2).await?;
    provisioner()
        .await?
        .fail("create", "Access denied for user skyport_root@10.0.0.5");

    let response = app
        .post(url(&f, ""))
        .acting_as(&f.owner)
        .json(new_database("valid_name", "%", &host))
        .await;
    response.assert_status(422).assert_json_path(
        "errors.database.0",
        "Could not create the database on the host. Please contact an administrator.",
    );
    assert!(!response.text().contains("skyport_root"));
    assert!(!response.text().contains("10.0.0.5"));
    assert_eq!(count_for(&f.server).await?, 0);

    Ok(())
}

#[laravel::test(app = with_fake_provisioner)]
async fn subuser_database_permissions_enforce_read_view_password_create_rotate_and_delete(
    app: Application,
) -> laravel::Result<()> {
    let (f, host) = database_fixture(2).await?;
    let existing = database_on(&f.server, &host, "core", "SecretDatabasePassword99").await?;
    let subuser = app::testing::user().await?;
    let mut share = client_support::share(&f.server, &subuser, &["control.console"]).await?;
    let rotate = url(&f, &format!("/{}/rotate-password", existing.id));
    let delete = url(&f, &format!("/{}", existing.id));
    let set = |permissions: &[&str]| json!(permissions);

    app.get(url(&f, "")).acting_as(&subuser).await.assert_status(403);
    app.post(url(&f, ""))
        .acting_as(&subuser)
        .json(new_database("sub_db", "%", &host))
        .await
        .assert_status(403);
    app.post(&rotate).acting_as(&subuser).await.assert_status(403);
    app.delete(&delete).acting_as(&subuser).await.assert_status(403);

    update!(share {
        permissions: set(&["database.read"])
    })
    .await?;
    let response = app.get(url(&f, "")).acting_as(&subuser).await;
    response
        .assert_ok()
        .assert_inertia()
        .equals("canViewPassword", false)
        .has_count("databases", 1)
        .equals("databases.0.database", existing.database.as_str())
        .equals("databases.0.password", json!(null));
    assert!(!response.text().contains("SecretDatabasePassword99"));
    assert!(!response.text().contains("HostRootSecret1234"));
    app.post(url(&f, ""))
        .acting_as(&subuser)
        .json(new_database("sub_db", "%", &host))
        .await
        .assert_status(403);
    app.post(url(&f, ""))
        .acting_as(&subuser)
        .json(json!({}))
        .await
        .assert_status(403);
    app.post(&rotate).acting_as(&subuser).await.assert_status(403);
    app.delete(&delete).acting_as(&subuser).await.assert_status(403);

    update!(share {
        permissions: set(&["database.read", "database.view_password"])
    })
    .await?;
    app.get(url(&f, ""))
        .acting_as(&subuser)
        .await
        .assert_inertia()
        .equals("canViewPassword", true)
        .equals("databases.0.password", "SecretDatabasePassword99");

    update!(share {
        permissions: set(&["database.read", "database.create", "database.update", "database.delete"])
    })
    .await?;
    app.post(url(&f, ""))
        .acting_as(&subuser)
        .json(new_database("sub_db", "%", &host))
        .await
        .assert_redirect()
        .assert_session_has("success", "Database created.");
    app.post(&rotate)
        .acting_as(&subuser)
        .await
        .assert_redirect()
        .assert_session_has("success", "Database password rotated.");
    let rotated = ServerDatabase::find_or_fail(existing.id).await?.password.into_inner();
    assert_ne!(rotated, "SecretDatabasePassword99");
    app.delete(&delete)
        .acting_as(&subuser)
        .await
        .assert_redirect()
        .assert_session_has("success", "Database deleted.");
    assert!(ServerDatabase::find(existing.id).await?.is_none());

    let operations: Vec<_> = provisioner()
        .await?
        .calls()
        .into_iter()
        .map(|call| call.operation)
        .collect();
    assert_eq!(operations, vec!["create", "rotate", "drop"]);
    assert_eq!(
        provisioner().await?.calls()[1].password.as_deref(),
        Some(rotated.as_str())
    );

    Ok(())
}

#[laravel::test(app = with_fake_provisioner)]
async fn cannot_rotate_or_delete_another_servers_database_and_keeps_row_if_remote_drop_fails(
    app: Application,
) -> laravel::Result<()> {
    let (f, host) = database_fixture(2).await?;
    let (node_id, cargo_id, owner_id) = (f.node.id, f.cargo.id, f.owner.id);
    let other_server = Server::factory()
        .state(move |server, _| {
            server
                .node_id(node_id)
                .cargo_id(cargo_id)
                .user_id(owner_id)
                .database_limit(2)
        })
        .create()
        .await?;
    let other = database_on(&other_server, &host, "other", "OtherPassword123").await?;
    let own = database_on(&f.server, &host, "own", "OwnPassword12345").await?;

    for request in [
        app.post(url(&f, &format!("/{}/rotate-password", other.id))),
        app.delete(url(&f, &format!("/{}", other.id))),
    ] {
        request
            .acting_as(&f.owner)
            .header("accept", "application/json")
            .await
            .assert_status(422)
            .assert_json_path("message", "This database does not belong to this server.");
    }
    app.post(url(&f, "/999999/rotate-password"))
        .acting_as(&f.owner)
        .await
        .assert_status(404);

    let fake = provisioner().await?;
    fake.fail("drop", "Database host unreachable");
    fake.fail("rotate", "Database host unreachable");
    app.delete(url(&f, &format!("/{}", own.id)))
        .acting_as(&f.owner)
        .json(json!({}))
        .await
        .assert_status(422)
        .assert_json_path(
            "errors.database.0",
            "Could not remove the database from the host. Please contact an administrator.",
        );
    app.post(url(&f, &format!("/{}/rotate-password", own.id)))
        .acting_as(&f.owner)
        .json(json!({}))
        .await
        .assert_status(422)
        .assert_json_path(
            "errors.database.0",
            "Could not rotate the database password. Please contact an administrator.",
        );
    let kept = ServerDatabase::find_or_fail(own.id).await?;
    assert_eq!(kept.password.into_inner(), "OwnPassword12345");

    Ok(())
}

#[laravel::test(app = with_fake_provisioner)]
async fn database_mutations_are_throttled(app: Application) -> laravel::Result<()> {
    let (f, host) = database_fixture(0).await?;
    let user: &User = &f.owner;

    for _ in 0..10 {
        app.post(url(&f, ""))
            .acting_as(user)
            .json(new_database("x", "%", &host))
            .await
            .assert_status(422);
    }
    app.post(url(&f, ""))
        .acting_as(user)
        .json(new_database("x", "%", &host))
        .await
        .assert_too_many_requests();
    app.delete(url(&f, "/999999"))
        .acting_as(user)
        .await
        .assert_too_many_requests();
    app.get(url(&f, "")).acting_as(user).await.assert_ok();

    Ok(())
}

/// `ServerDatabaseCleanupService::dropAllForServers`: every database of the servers is dropped on
/// its host, best effort, and the failures are counted.
#[laravel::test(app = with_fake_provisioner)]
async fn cleanup_drops_every_database_of_the_servers_and_counts_failures(_app: Application) -> laravel::Result<()> {
    use app::services::database_provisioner::drop_all_for_servers;

    let (f, host) = database_fixture(5).await?;
    let (server_id, host_id) = (f.server.id, host.id);
    for name in ["s1_first", "s1_second"] {
        ServerDatabase::factory()
            .state(move |database, _| {
                database
                    .server_id(server_id)
                    .database_host_id(host_id)
                    .database(name.to_owned())
            })
            .create()
            .await?;
    }
    let other = ServerDatabase::factory().create().await?;

    assert_eq!(drop_all_for_servers(&[]).await?, 0);
    assert!(provisioner().await?.calls().is_empty());

    assert_eq!(drop_all_for_servers(&[server_id]).await?, 0);
    let dropped: Vec<Option<String>> = provisioner()
        .await?
        .calls()
        .into_iter()
        .map(|call| {
            assert_eq!((call.operation, call.host_id), ("drop", host_id));
            call.database
        })
        .collect();
    assert_eq!(dropped, [Some("s1_first".to_owned()), Some("s1_second".to_owned())]);

    provisioner().await?.fail("drop", "Access denied");
    assert_eq!(drop_all_for_servers(&[server_id, other.server_id]).await?, 3);

    Ok(())
}
