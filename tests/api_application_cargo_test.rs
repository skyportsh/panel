//! The Application API's cargo, depot and database hosts, ported from `ApplicationApiTest.php`
//! (cargo create, depot listing, database host create/test/delete without exposing passwords),
//! with the import, update, uniqueness, depot and database host refusal paths PHP left untested.

mod api_support;
mod client_support;

use api_support::*;
use app::models::{Cargo, DatabaseHost, Node, Server, ServerDatabase};
use app::services::cargo_definitions;
use app::testing::admin;
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

fn egg() -> Value {
    json!({
        "meta": { "version": "PTDL_v2", "update_url": null },
        "name": "Paper",
        "author": "parker@pterodactyl.io",
        "description": "Spigot fork.",
        "features": ["eula"],
        "docker_images": { "Java 21": "ghcr.io/ptero-eggs/yolks:java_21" },
        "file_denylist": [],
        "startup": "java -jar {{SERVER_JARFILE}}",
        "config": { "files": "{}", "startup": "{}", "logs": "{}", "stop": "stop" },
        "scripts": { "installation": { "script": "echo", "container": "alpine", "entrypoint": "ash" } },
        "variables": [{
            "name": "Server Jar File",
            "description": "",
            "env_variable": "SERVER_JARFILE",
            "default_value": "server.jar",
            "user_viewable": true,
            "user_editable": true,
            "rules": "required|string",
            "field_type": "text",
        }],
    })
}

async fn server_using(cargo: &Cargo) -> laravel::Result<Server> {
    let cargo_id = cargo.id;
    Server::factory()
        .state(move |server, _| server.cargo_id(cargo_id))
        .create()
        .await
}

// ---------------------------------------------------------------- cargo

#[laravel::test]
async fn cargo_is_created_listed_and_shown(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.cargo.*"]).await?;

    let response = app
        .post(app_api("/cargo"))
        .token(&token)
        .json(json!({
            "name": "Paper 1.21",
            "author": "PaperMC",
            "description": "Minecraft Paper runtime",
            "startup": "java -jar server.jar nogui",
        }))
        .await;
    response
        .assert_created()
        .assert_json_path("object", "cargo")
        .assert_json_path("attributes.name", "Paper 1.21")
        .assert_json_path("attributes.slug", "paper-121")
        .assert_json_path("attributes.author", "PaperMC")
        .assert_json_path("attributes.description", "Minecraft Paper runtime")
        .assert_json_path("attributes.startup_command", "java -jar server.jar nogui")
        .assert_json_path("attributes.requires_privileged", false)
        .assert_json_path("attributes.source_type", "native")
        .assert_json_path("attributes.variables_count", 0)
        .assert_json_path("attributes.variables", json!([]))
        .assert_json_missing_path("attributes.servers_count");
    assert!(response.json()["attributes"]["cargofile"].as_str().is_some());
    assert!(response.json()["attributes"]["definition"].is_object());
    let id = response.json()["attributes"]["id"].as_i64().unwrap();

    let mut other = Cargo::factory().create().await?;
    update!(other {
        name: "Other",
        author: "Someone",
        source_type: "pterodactyl",
        docker_images: Some(json!({ "Java 17": "java:17", "Java 21": "java:21" })),
    })
    .await?;
    server_using(&other).await?;

    let listing = app.get(app_api("/cargo")).token(&token).await;
    listing.assert_ok().assert_json_path("data.0.object", "cargo");
    let ids: Vec<i64> = listing.json()["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["attributes"]["id"].as_i64().unwrap())
        .collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(ids, sorted);

    app.get(app_api("/cargo?source_type=pterodactyl&include_definition=false"))
        .token(&token)
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", other.id)
        .assert_json_path("data.0.attributes.servers_count", 1)
        .assert_json_path("data.0.attributes.docker_images_count", 2)
        .assert_json_path("data.0.attributes.docker_images.Java 21", "java:21")
        .assert_json_missing_path("data.0.attributes.definition")
        .assert_json_missing_path("data.0.attributes.cargofile");
    app.get(app_api("/cargo?search=PaperMC"))
        .token(&token)
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", id)
        .assert_json_path("data.0.attributes.servers_count", 0);
    let with_definition = app.get(app_api("/cargo?search=paper-121")).token(&token).await;
    assert!(with_definition.json()["data"][0]["attributes"]["definition"].is_object());

    app.get(app_api(&format!("/cargo/{}", other.id)))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("attributes.name", "Other")
        .assert_json_path("attributes.servers_count", 1);
    app.get(app_api("/cargo/999999")).token(&token).await.assert_not_found();

    Ok(())
}

#[laravel::test]
async fn cargo_creation_is_validated_and_names_stay_unique(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.cargo.create"]).await?;

    let response = app.post(app_api("/cargo")).token(&token).json(json!({})).await;
    response.assert_unprocessable();
    assert_eq!(error_fields(&response.json()), ["name", "author", "startup"]);
    response
        .assert_json_path("errors.0.detail", "Please enter a cargo name.")
        .assert_json_path("errors.1.detail", "Please enter a cargo author.")
        .assert_json_path("errors.2.detail", "Please enter a startup command.");

    let body = json!({ "name": "Paper", "author": "a", "startup": "run" });
    app.post(app_api("/cargo"))
        .token(&token)
        .json(body.clone())
        .await
        .assert_created();
    app.post(app_api("/cargo"))
        .token(&token)
        .json(body)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "name")
        .assert_json_path("errors.0.detail", "That cargo name is already in use.");

    // A different name with the same slug.
    app.post(app_api("/cargo"))
        .token(&token)
        .json(json!({ "name": "paper", "author": "a", "startup": "run" }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "slug")
        .assert_json_path("errors.0.detail", "A cargo with that slug already exists.");
    assert_eq!(Cargo::query().filter(Cargo::slug.eq("paper")).count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn cargo_is_imported_from_eggs(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.cargo.import"]).await?;

    app.post(app_api("/cargo/import"))
        .token(&token)
        .json(json!({ "content": egg().to_string() }))
        .await
        .assert_created()
        .assert_json_path("attributes.name", "Paper")
        .assert_json_path("attributes.source_type", "pterodactyl")
        .assert_json_path("attributes.variables_count", 1)
        .assert_json_path("attributes.docker_images.Java 21", "ghcr.io/ptero-eggs/yolks:java_21");

    let response = app
        .post(app_api("/cargo/import"))
        .token(&token)
        .json(json!({ "content": egg().to_string() }))
        .await;
    response.assert_unprocessable();
    assert_eq!(error_fields(&response.json()), ["name", "slug"]);

    for (content, message) in [
        ("not json", "The import file must be valid JSON."),
        ("", "Paste a .cargofile or Pterodactyl egg export to import."),
    ] {
        app.post(app_api("/cargo/import"))
            .token(&token)
            .json(json!({ "content": content }))
            .await
            .assert_unprocessable()
            .assert_json_path("errors.0.source.field", "content")
            .assert_json_path("errors.0.detail", message);
    }

    let (_, create_only) = application_key(&admin, &["admin.cargo.create"]).await?;
    app.post(app_api("/cargo/import"))
        .token(&create_only)
        .json(json!({ "content": egg().to_string() }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.cargo.import"));

    Ok(())
}

#[laravel::test]
async fn cargo_is_updated_from_its_cargofile(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.cargo.update"]).await?;
    let mut cargo = Cargo::factory().create().await?;
    update!(cargo {
        requires_privileged: true
    })
    .await?;
    let taken = Cargo::factory().create().await?;
    let definition = cargo_definitions::starter("Renamed", "ops", Some("New"), "./boot.sh").unwrap();
    let cargofile = cargo_definitions::serialize(&definition);

    app.patch(app_api(&format!("/cargo/{}", cargo.id)))
        .token(&token)
        .json(json!({ "cargofile": cargofile }))
        .await
        .assert_ok()
        .assert_json_path("attributes.name", "Renamed")
        .assert_json_path("attributes.slug", "renamed")
        .assert_json_path("attributes.startup_command", "./boot.sh")
        .assert_json_path("attributes.requires_privileged", true);
    app.patch(app_api(&format!("/cargo/{}", cargo.id)))
        .token(&token)
        .json(json!({ "cargofile": cargofile, "requires_privileged": false }))
        .await
        .assert_ok()
        .assert_json_path("attributes.requires_privileged", false);
    assert!(!Cargo::find_or_fail(cargo.id).await?.requires_privileged);

    let clash = cargo_definitions::starter(&taken.name, "ops", None, "run").unwrap();
    let response = app
        .patch(app_api(&format!("/cargo/{}", cargo.id)))
        .token(&token)
        .json(json!({ "cargofile": cargo_definitions::serialize(&clash) }))
        .await;
    response.assert_unprocessable();
    assert_eq!(error_fields(&response.json()), ["name", "slug"]);

    for (cargofile, message) in [
        ("", "Please provide a cargofile definition."),
        ("{", "The cargofile must be valid JSON."),
    ] {
        app.patch(app_api(&format!("/cargo/{}", cargo.id)))
            .token(&token)
            .json(json!({ "cargofile": cargofile }))
            .await
            .assert_unprocessable()
            .assert_json_path("errors.0.source.field", "cargofile")
            .assert_json_path("errors.0.detail", message);
    }
    app.patch(app_api("/cargo/999999"))
        .token(&token)
        .json(json!({ "cargofile": cargofile }))
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn cargo_is_deleted_singly_and_in_bulk(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.cargo.delete"]).await?;
    let first = Cargo::factory().create().await?;
    let second = Cargo::factory().create().await?;
    let third = Cargo::factory().create().await?;

    app.delete(app_api(&format!("/cargo/{}", first.id)))
        .token(&token)
        .await
        .assert_no_content();
    assert!(Cargo::find(first.id).await?.is_none());

    app.delete(app_api("/cargo/bulk"))
        .token(&token)
        .json(json!({ "ids": [second.id, third.id] }))
        .await
        .assert_ok()
        .assert_json_path("object", "bulk_cargo_deletion")
        .assert_json_path("attributes.deleted_count", 2);
    assert_eq!(Cargo::query().count().await?, 0);

    for (body, field) in [
        (json!({}), "ids"),
        (json!({ "ids": [] }), "ids"),
        (json!({ "ids": [999999] }), "ids.0"),
    ] {
        app.delete(app_api("/cargo/bulk"))
            .token(&token)
            .json(body)
            .await
            .assert_unprocessable()
            .assert_json_path("errors.0.source.field", field);
    }
    let too_many: Vec<i64> = (1..=101).collect();
    app.delete(app_api("/cargo/bulk"))
        .token(&token)
        .json(json!({ "ids": too_many }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "ids");

    let (_, read_only) = application_key(&admin, &["admin.cargo.read"]).await?;
    app.delete(app_api("/cargo/bulk"))
        .token(&read_only)
        .json(json!({ "ids": [] }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.cargo.delete"));

    Ok(())
}

#[laravel::test]
async fn cargo_needs_an_application_key_of_an_admin(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let client = issue(&admin, &["*"], None).await?;
    let (_, token) = application_key(&admin, &["*"]).await?;

    app.get(app_api("/cargo"))
        .token(&client)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "AuthorizationException");
    app.post(app_api("/cargo")).json(json!({})).await.assert_unauthorized();

    let mut demoted = admin.clone();
    update!(demoted { is_admin: false }).await?;
    app.post(app_api("/cargo"))
        .token(&token)
        .json(json!({}))
        .await
        .assert_forbidden()
        .assert_json_path(
            "errors.0.detail",
            "Application API keys require an active administrator account.",
        );

    Ok(())
}

// ---------------------------------------------------------------- depot

#[laravel::test]
async fn the_depot_is_listed_and_installs_entries_once(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.depot.*"]).await?;

    app.get(app_api("/depot"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("object", "depot_catalog")
        .assert_json_path("attributes.source_url", "https://github.com/skyportsh/depot")
        .assert_json_path("attributes.items.0.key", "minecraft-vanilla")
        .assert_json_path("attributes.installed", json!([]));

    let response = app.post(app_api("/depot/minecraft-paper/install")).token(&token).await;
    response
        .assert_created()
        .assert_json_path("object", "cargo")
        .assert_json_path("attributes.name", "Minecraft: Paper")
        .assert_json_path("attributes.slug", "minecraft-paper")
        .assert_json_path("attributes.requires_privileged", false)
        .assert_json_path("meta.already_installed", false);
    let id = response.json()["attributes"]["id"].as_i64().unwrap();

    app.post(app_api("/depot/minecraft-paper/install"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("attributes.id", id)
        .assert_json_path("meta.already_installed", true);
    assert_eq!(
        Cargo::query().filter(Cargo::slug.eq("minecraft-paper")).count().await?,
        1
    );
    app.get(app_api("/depot"))
        .token(&token)
        .await
        .assert_json_path("attributes.installed.minecraft-paper", id);

    app.post(app_api("/depot/does-not-exist/install"))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "key")
        .assert_json_path("errors.0.detail", "That depot entry does not exist.");

    let (_, read_only) = application_key(&admin, &["admin.depot.read"]).await?;
    app.post(app_api("/depot/minecraft-paper/install"))
        .token(&read_only)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.depot.install"));

    Ok(())
}

#[laravel::test]
async fn depot_cargo_in_use_is_never_removed(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.depot.*"]).await?;

    // Not installed: nothing to do.
    app.delete(app_api("/depot/minecraft-paper"))
        .token(&token)
        .await
        .assert_no_content();
    app.delete(app_api("/depot/does-not-exist"))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "key");

    app.post(app_api("/depot/minecraft-paper/install"))
        .token(&token)
        .await
        .assert_created();
    let cargo = Cargo::query()
        .filter(Cargo::slug.eq("minecraft-paper"))
        .first()
        .await?
        .unwrap();
    server_using(&cargo).await?;
    server_using(&cargo).await?;

    app.delete(app_api("/depot/minecraft-paper"))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "key")
        .assert_json_path(
            "errors.0.detail",
            "Minecraft: Paper is used by 2 servers. Remove them first.",
        );
    Server::query().filter(Server::cargo_id.eq(cargo.id)).delete().await?;

    app.delete(app_api("/depot/minecraft-paper"))
        .token(&token)
        .await
        .assert_no_content();
    assert!(Cargo::find(cargo.id).await?.is_none());

    Ok(())
}

// ---------------------------------------------------------------- database hosts

fn host_body(name: &str) -> Value {
    json!({
        "name": name,
        "host": "127.0.0.1",
        "port": 3306,
        "username": "skyport",
        "password": "UltraSecretDbHost!9",
    })
}

async fn database_on(host: &DatabaseHost) -> laravel::Result<ServerDatabase> {
    let host_id = host.id;
    ServerDatabase::factory()
        .state(move |database, _| database.database_host_id(host_id))
        .create()
        .await
}

#[laravel::test(app = with_fake_provisioner)]
async fn database_hosts_are_created_tested_and_deleted(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.database_hosts.*"]).await?;
    let node = Node::factory().state(|node, _| node.name("EU-1")).create().await?;

    let mut body = host_body("DB EU-1");
    body["node_id"] = json!(node.id);
    let response = app.post(app_api("/database-hosts")).token(&token).json(body).await;
    response
        .assert_created()
        .assert_json_path("object", "database_host")
        .assert_json_path("attributes.name", "DB EU-1")
        .assert_json_path("attributes.host", "127.0.0.1")
        .assert_json_path("attributes.port", 3306)
        .assert_json_path("attributes.username", "skyport")
        .assert_json_path("attributes.node_id", node.id)
        .assert_json_path("attributes.node.id", node.id)
        .assert_json_path("attributes.node.name", "EU-1")
        .assert_json_path("attributes.databases_count", 0)
        .assert_json_path("attributes.has_capacity", true)
        .assert_json_missing_path("attributes.password")
        .assert_json_missing_path("attributes.databases");
    let id = response.json()["attributes"]["id"].as_i64().unwrap();
    let host = DatabaseHost::find_or_fail(id).await?;
    assert_eq!(host.password.clone().into_inner(), "UltraSecretDbHost!9");

    app.post(app_api(&format!("/database-hosts/{id}/test")))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("object", "database_host_connection")
        .assert_json_path("attributes.database_host_id", id)
        .assert_json_path("attributes.connected", true);
    assert_eq!(provisioner().await?.calls()[0].operation, "test");
    assert_eq!(provisioner().await?.calls()[0].host_id, id);

    provisioner().await?.fail("test", "Access denied for user 'skyport'");
    app.post(app_api(&format!("/database-hosts/{id}/test")))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "host")
        .assert_json_path("errors.0.detail", "Access denied for user 'skyport'");

    app.delete(app_api(&format!("/database-hosts/{id}")))
        .token(&token)
        .await
        .assert_no_content();
    assert!(DatabaseHost::find(id).await?.is_none());
    app.post(app_api(&format!("/database-hosts/{id}/test")))
        .token(&token)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn database_hosts_are_listed_shown_and_filtered(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.database_hosts.read"]).await?;
    let node = Node::factory().state(|node, _| node.name("EU-1")).create().await?;
    let mut first = DatabaseHost::factory().create().await?;
    update!(first {
        name: "Primary",
        node_id: Some(node.id),
        max_databases: Some(1)
    })
    .await?;
    let mut second = DatabaseHost::factory().create().await?;
    update!(second { name: "Secondary" }).await?;
    let database = database_on(&first).await?;

    app.get(app_api("/database-hosts"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("meta.pagination.total", 2)
        .assert_json_path("data.0.attributes.id", first.id)
        .assert_json_path("data.0.attributes.databases_count", 1)
        .assert_json_path("data.0.attributes.has_capacity", false)
        .assert_json_path("data.1.attributes.databases_count", 0)
        .assert_json_missing_path("data.0.attributes.node")
        .assert_json_missing_path("data.0.attributes.databases")
        .assert_json_missing_path("data.0.attributes.password");
    app.get(app_api("/database-hosts?include=node,databases"))
        .token(&token)
        .await
        .assert_json_path("data.0.attributes.node.name", "EU-1")
        .assert_json_path("data.1.attributes.node", Value::Null)
        .assert_json_path("data.0.attributes.databases.0.id", database.id)
        .assert_json_path("data.0.attributes.databases.0.server_id", database.server_id)
        .assert_json_path("data.0.attributes.databases.0.database", database.database.as_str())
        .assert_json_missing_path("data.0.attributes.databases.0.password")
        .assert_json_path("data.1.attributes.databases", json!([]));
    app.get(app_api(&format!("/database-hosts?node_id={}", node.id)))
        .token(&token)
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", first.id);
    app.get(app_api("/database-hosts?search=Second"))
        .token(&token)
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", second.id);

    app.get(app_api(&format!("/database-hosts/{}", first.id)))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("attributes.node.id", node.id)
        .assert_json_path("attributes.databases_count", 1)
        .assert_json_path("attributes.databases.0.id", database.id);
    app.get(app_api("/database-hosts/999999"))
        .token(&token)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn database_hosts_are_validated_and_updated(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.database_hosts.*"]).await?;
    let host = DatabaseHost::factory().create().await?;
    let other = DatabaseHost::factory().create().await?;

    let response = app.post(app_api("/database-hosts")).token(&token).json(json!({})).await;
    response.assert_unprocessable();
    assert_eq!(
        error_fields(&response.json()),
        ["name", "host", "port", "username", "password"]
    );
    app.post(app_api("/database-hosts"))
        .token(&token)
        .json(json!({
            "name": other.name,
            "host": "http://db.example.com",
            "port": 70000,
            "username": "u",
            "password": "p",
            "max_databases": -1,
            "node_id": 999999,
        }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.detail", "That database host name is already in use.")
        .assert_json_path("errors.1.source.field", "host")
        .assert_json_path("errors.2.detail", "The port must be between 1 and 65535.")
        .assert_json_path("errors.3.detail", "The maximum database limit must be 0 or greater.")
        .assert_json_path("errors.4.detail", "Please choose a valid node.");

    // Its own name isn't a clash, and a blank password keeps the stored one.
    let before = host.password.clone().into_inner();
    let mut body = host_body(&host.name);
    body["password"] = json!("");
    body["max_databases"] = json!(5);
    app.patch(app_api(&format!("/database-hosts/{}", host.id)))
        .token(&token)
        .json(body)
        .await
        .assert_ok()
        .assert_json_path("attributes.username", "skyport")
        .assert_json_path("attributes.max_databases", 5)
        .assert_json_path("attributes.node", Value::Null)
        .assert_json_path("attributes.databases_count", 0)
        .assert_json_missing_path("attributes.password");
    assert_eq!(DatabaseHost::find_or_fail(host.id).await?.password.into_inner(), before);

    app.patch(app_api(&format!("/database-hosts/{}", host.id)))
        .token(&token)
        .json(host_body("Renamed"))
        .await
        .assert_ok()
        .assert_json_path("attributes.name", "Renamed");
    assert_eq!(
        DatabaseHost::find_or_fail(host.id).await?.password.into_inner(),
        "UltraSecretDbHost!9"
    );
    app.patch(app_api(&format!("/database-hosts/{}", host.id)))
        .token(&token)
        .json(host_body(&other.name))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.detail", "That database host name is already in use.");

    let (_, read_only) = application_key(&admin, &["admin.database_hosts.read"]).await?;
    app.patch(app_api(&format!("/database-hosts/{}", host.id)))
        .token(&read_only)
        .json(json!({}))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.database_hosts.update"));

    Ok(())
}

#[laravel::test]
async fn database_hosts_in_use_are_never_deleted(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.database_hosts.delete"]).await?;
    let used = DatabaseHost::factory().create().await?;
    let free = DatabaseHost::factory().create().await?;
    let spare = DatabaseHost::factory().create().await?;
    database_on(&used).await?;

    app.delete(app_api(&format!("/database-hosts/{}", used.id)))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "host")
        .assert_json_path(
            "errors.0.detail",
            "Cannot delete a database host that still has active server databases.",
        );
    app.delete(app_api("/database-hosts/bulk"))
        .token(&token)
        .json(json!({ "ids": [free.id, used.id] }))
        .await
        .assert_unprocessable()
        .assert_json_path(
            "errors.0.detail",
            "Cannot delete database hosts that still have active server databases.",
        );
    assert!(DatabaseHost::find(free.id).await?.is_some());

    app.delete(app_api("/database-hosts/bulk"))
        .token(&token)
        .json(json!({ "ids": [free.id, spare.id, free.id] }))
        .await
        .assert_ok()
        .assert_json_path("object", "bulk_database_host_deletion")
        .assert_json_path("attributes.deleted_count", 2);
    assert_eq!(DatabaseHost::query().count().await?, 1);
    app.delete(app_api("/database-hosts/bulk"))
        .token(&token)
        .json(json!({ "ids": [999999] }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "ids.0");

    Ok(())
}
