//! Ports of `tests/Feature/Admin/CargoTest.php` and `DepotTest.php` (the install-script checks
//! of `DepotTest.php` are unit tests in `src/services/depot.rs`).

use app::models::{Cargo, Server};
use app::services::cargo_definitions::{self, VERSION};
use app::testing::{admin, user};
use laravel::testing::prelude::*;
use laravel::time::{SignedDuration, Timestamp};
use serde_json::{Value, json};

fn minutes_ago(minutes: i64) -> Timestamp {
    laravel::now().timestamp() - SignedDuration::from_mins(minutes)
}

fn egg() -> Value {
    json!({
        "_comment": "Pterodactyl egg export",
        "meta": { "version": "PTDL_v2", "update_url": null },
        "exported_at": "2026-03-27T14:32:59+01:00",
        "name": "Paper",
        "author": "parker@pterodactyl.io",
        "description": "High performance Spigot fork that aims to fix gameplay and mechanics inconsistencies.",
        "features": ["eula", "java_version"],
        "docker_images": { "Java 21": "ghcr.io/ptero-eggs/yolks:java_21" },
        "file_denylist": ["server.properties"],
        "file_hidden_list": [".env"],
        "startup": "java -jar {{SERVER_JARFILE}}",
        "config": {
            "files": "{}",
            "startup": "{\"done\":\")! For help, type \"}",
            "logs": "{}",
            "stop": "stop",
        },
        "scripts": {
            "installation": {
                "script": "#!/bin/ash\\necho installing",
                "container": "ghcr.io/ptero-eggs/installers:alpine",
                "entrypoint": "ash",
            },
        },
        "variables": [{
            "name": "Server Jar File",
            "description": "The name of the server jarfile to run.",
            "env_variable": "SERVER_JARFILE",
            "default_value": "server.jar",
            "user_viewable": true,
            "user_editable": true,
            "rules": "required|string",
            "field_type": "text",
        }],
    })
}

async fn cargo_by_slug(slug: &str) -> laravel::Result<Option<Cargo>> {
    Cargo::query().filter(Cargo::slug.eq(slug)).first().await
}

#[laravel::test]
async fn non_admins_can_not_reach_cargo_or_the_depot(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let cargo = Cargo::factory().create().await?;
    let path = format!("/admin/cargo/{}", cargo.id);

    app.get("/admin/cargo").acting_as(&user).await.assert_forbidden();
    app.post("/admin/cargo")
        .acting_as(&user)
        .form([("name", "Hack"), ("author", "me"), ("startup", "./x")])
        .await
        .assert_forbidden();
    app.post("/admin/cargo/import")
        .acting_as(&user)
        .form([("content", egg().to_string())])
        .await
        .assert_forbidden();
    app.patch(&path)
        .acting_as(&user)
        .form([("cargofile", "{}"), ("requires_privileged", "1")])
        .await
        .assert_forbidden();
    app.delete(&path).acting_as(&user).await.assert_forbidden();
    app.delete("/admin/cargo/bulk-destroy")
        .acting_as(&user)
        .json(json!({ "ids": [cargo.id] }))
        .await
        .assert_forbidden();
    app.post("/admin/depot/minecraft-vanilla/install")
        .acting_as(&user)
        .await
        .assert_forbidden();
    app.delete("/admin/depot/minecraft-vanilla")
        .acting_as(&user)
        .await
        .assert_forbidden();

    assert!(Cargo::find(cargo.id).await?.is_some());
    assert!(cargo_by_slug("minecraft-vanilla").await?.is_none());

    Ok(())
}

#[laravel::test]
async fn admins_see_search_and_page_through_cargo(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let paper = Cargo::factory()
        .state(|cargo, _| cargo.name("Paper").slug("paper"))
        .create()
        .await?;
    Cargo::factory()
        .state(|cargo, _| cargo.name("Velocity").slug("velocity"))
        .create()
        .await?;

    app.get("/admin/cargo")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/cargo")
        .has_count("cargo.data", 2)
        .has("filters")
        .equals("depot_updates", 0);

    app.get("/admin/cargo?search=Pap")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("cargo.data", 1)
        .equals("cargo.data.0.id", paper.id)
        .equals("cargo.data.0.name", "Paper")
        .equals("cargo.data.0.requires_privileged", false)
        .equals("filters.search", "Pap");

    for number in 1..=11_i64 {
        let updated_at = minutes_ago(20 - number);
        Cargo::factory()
            .state(move |cargo, _| {
                cargo
                    .name(format!("Cargo {number}"))
                    .slug(format!("cargo-{number}"))
                    .updated_at(Some(updated_at))
            })
            .create()
            .await?;
    }
    app.get("/admin/cargo?search=Cargo&page=2")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("cargo.current_page", 2)
        .equals("cargo.last_page", 2)
        .equals("cargo.total", 11)
        .has_count("cargo.data", 1)
        .equals("cargo.data.0.name", "Cargo 1");

    Ok(())
}

#[laravel::test]
async fn admins_create_cargo_from_the_starter_definition(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    app.post("/admin/cargo")
        .acting_as(&admin)
        .form([
            ("name", "Paper"),
            ("author", "hello@skyport.sh"),
            ("description", "High performance Java server"),
            ("startup", "java -jar server.jar"),
        ])
        .await
        .assert_redirect()
        .assert_session_has("success", "Cargo created.");

    let cargo = cargo_by_slug("paper").await?.expect("the cargo should exist");
    assert_eq!(cargo.name, "Paper");
    assert_eq!(cargo.definition["meta"]["version"], VERSION);
    assert_eq!(cargo.startup_command.as_deref(), Some("java -jar server.jar"));
    assert_eq!(cargo.config_stop.as_deref(), Some("stop"));
    assert_eq!(cargo.file_hidden_list, Some(json!([])));
    assert_eq!(cargo.description.as_deref(), Some("High performance Java server"));
    assert!(!cargo.requires_privileged);

    app.post("/admin/cargo")
        .acting_as(&admin)
        .from("/admin/cargo")
        .form([("name", "Paper"), ("author", ""), ("startup", "")])
        .await
        .assert_redirect_back_with_errors(&["name", "author", "startup"])
        .assert_session_has("errors.default.name.0", "That cargo name is already in use.")
        .assert_session_has("errors.default.author.0", "Please enter a cargo author.")
        .assert_session_has("errors.default.startup.0", "Please enter a startup command.");

    // A different name with the same slug clashes on the slug.
    app.post("/admin/cargo")
        .acting_as(&admin)
        .from("/admin/cargo")
        .form([("name", "PAPER!"), ("author", "me"), ("startup", "./start")])
        .await
        .assert_redirect_back_with_errors(&["slug"])
        .assert_session_has("errors.default.slug.0", "A cargo with that slug already exists.");

    Ok(())
}

#[laravel::test]
async fn admins_import_pterodactyl_eggs(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    app.post("/admin/cargo/import")
        .acting_as(&admin)
        .form([("content", egg().to_string())])
        .await
        .assert_redirect()
        .assert_session_has("success", "Cargo imported.");

    let cargo = cargo_by_slug("paper").await?.expect("the cargo should exist");
    assert_eq!(cargo.source_type, "pterodactyl");
    assert_eq!(cargo.definition["meta"]["source_format"], "pterodactyl");
    assert_eq!(cargo.definition["variables"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        cargo.config_startup.as_deref(),
        Some("{\"done\":\")! For help, type \"}")
    );
    assert_eq!(cargo.config_stop.as_deref(), Some("stop"));
    assert_eq!(cargo.config_files.as_deref(), Some("{}"));
    assert_eq!(cargo.file_denylist, Some(json!(["server.properties"])));
    assert_eq!(cargo.file_hidden_list, Some(json!([".env"])));

    app.post("/admin/cargo/import")
        .acting_as(&admin)
        .from("/admin/cargo")
        .form([("content", egg().to_string())])
        .await
        .assert_redirect_back_with_errors(&["name", "slug"])
        .assert_session_has("errors.default.name.0", "That cargo name is already in use.");

    for (content, message) in [
        ("not json", "The import file must be valid JSON."),
        (
            r#"{"meta":{"version":"v9"}}"#,
            "Unsupported cargo format. Import a .cargofile or a Pterodactyl egg export.",
        ),
        ("", "Paste a .cargofile or Pterodactyl egg export to import."),
    ] {
        app.post("/admin/cargo/import")
            .acting_as(&admin)
            .from("/admin/cargo")
            .form([("content", content)])
            .await
            .assert_redirect_back_with_errors(&["content"])
            .assert_session_has("errors.default.content.0", message);
    }

    Ok(())
}

/// 25ad9e1: neither an egg nor a cargofile can ask for a privileged install container.
#[laravel::test]
async fn imports_can_never_enable_a_privileged_install_container(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    for version in ["PTDL_v2", VERSION] {
        let mut egg = egg();
        egg["meta"]["version"] = json!(version);
        egg["scripts"]["installation"]["requires_privileged"] = json!(true);

        app.post("/admin/cargo/import")
            .acting_as(&admin)
            .from("/admin/cargo")
            .form([("content", egg.to_string())])
            .await
            .assert_redirect_back_without_errors();

        let cargo = cargo_by_slug("paper").await?.expect("the cargo should exist");
        assert!(!cargo.requires_privileged, "{version}");
        assert!(
            cargo.definition["scripts"]["installation"]
                .get("requires_privileged")
                .is_none()
        );
        assert!(!cargo.cargofile.contains("requires_privileged"));
        cargo.delete().await?;
    }

    Ok(())
}

#[laravel::test]
async fn admins_update_cargo_from_the_cargofile(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let cargo = Cargo::factory().create().await?;
    let mut definition = cargo_definitions::starter(
        "Updated Cargo",
        "ops@skyport.sh",
        Some("Updated description"),
        "./boot.sh",
    )
    .expect("the starter definition is valid");
    definition["file_denylist"] = json!(["server.properties"]);
    definition["file_hidden_list"] = json!([".env"]);
    definition["config"]["startup"] = json!("{\n    \"done\": \")! For help, type \"\n}");
    definition["variables"] = json!([{
        "name": "Build Number",
        "description": "Build to install",
        "env_variable": "BUILD_NUMBER",
        "default_value": "latest",
        "user_viewable": true,
        "user_editable": true,
        "rules": "required|string|max:20",
        "field_type": "text",
    }]);

    app.patch(format!("/admin/cargo/{}", cargo.id))
        .acting_as(&admin)
        .form([("cargofile", cargo_definitions::serialize(&definition))])
        .await
        .assert_redirect()
        .assert_session_has("success", "Cargo updated.");

    let updated = Cargo::find_or_fail(cargo.id).await?;
    assert_eq!(updated.name, "Updated Cargo");
    assert_eq!(updated.slug, "updated-cargo");
    assert_eq!(updated.definition["variables"].as_array().map(Vec::len), Some(1));
    assert_eq!(updated.file_denylist, Some(json!(["server.properties"])));
    assert_eq!(updated.file_hidden_list, Some(json!([".env"])));
    assert_eq!(updated.config_stop.as_deref(), Some("stop"));
    assert!(
        updated
            .config_startup
            .as_deref()
            .unwrap_or_default()
            .contains("For help, type")
    );
    assert!(!updated.requires_privileged);

    for (cargofile, message) in [
        ("", "Please provide a cargofile definition."),
        ("{", "The cargofile must be valid JSON."),
        (r#"{"name":"x","author":"y"}"#, "Cargo startup command is required."),
    ] {
        app.patch(format!("/admin/cargo/{}", cargo.id))
            .acting_as(&admin)
            .from("/admin/cargo")
            .form([("cargofile", cargofile)])
            .await
            .assert_redirect_back_with_errors(&["cargofile"])
            .assert_session_has("errors.default.cargofile.0", message);
    }

    // Another cargo's name is a clash; its own isn't.
    let other = Cargo::factory().create().await?;
    definition["name"] = json!(other.name);
    app.patch(format!("/admin/cargo/{}", cargo.id))
        .acting_as(&admin)
        .from("/admin/cargo")
        .form([("cargofile", cargo_definitions::serialize(&definition))])
        .await
        .assert_redirect_back_with_errors(&["name", "slug"]);

    app.patch("/admin/cargo/999999")
        .acting_as(&admin)
        .form([("cargofile", "{}")])
        .await
        .assert_not_found();

    Ok(())
}

/// 25ad9e1: the cargofile can't toggle privileged installs, the explicit control can.
#[laravel::test]
async fn only_the_explicit_control_toggles_privileged_installs(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let cargo = Cargo::factory().create().await?;
    let mut definition = cargo_definitions::starter("Privileged Cargo", "ops@skyport.sh", None, "./boot.sh")
        .expect("the starter definition is valid");
    definition["scripts"]["installation"]["requires_privileged"] = json!(true);
    let cargofile = cargo_definitions::serialize(&definition);
    let path = format!("/admin/cargo/{}", cargo.id);
    let privileged = async || -> laravel::Result<bool> { Ok(Cargo::find_or_fail(cargo.id).await?.requires_privileged) };

    app.patch(&path)
        .acting_as(&admin)
        .from("/admin/cargo")
        .form([("cargofile", cargofile.as_str())])
        .await
        .assert_redirect_back_without_errors();
    assert!(!privileged().await?);

    app.patch(&path)
        .acting_as(&admin)
        .from("/admin/cargo")
        .form([("cargofile", cargofile.as_str()), ("requires_privileged", "1")])
        .await
        .assert_redirect_back_without_errors();
    assert!(privileged().await?);

    app.patch(&path)
        .acting_as(&admin)
        .from("/admin/cargo")
        .form([("cargofile", cargofile.as_str())])
        .await
        .assert_redirect_back_without_errors();
    assert!(privileged().await?);

    app.get("/admin/cargo")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("cargo.data.0.requires_privileged", true);

    app.patch(&path)
        .acting_as(&admin)
        .from("/admin/cargo")
        .form([("cargofile", cargofile.as_str()), ("requires_privileged", "0")])
        .await
        .assert_redirect_back_without_errors();
    assert!(!privileged().await?);

    Ok(())
}

#[laravel::test]
async fn admins_delete_and_bulk_delete_cargo(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let cargo = Cargo::factory().create().await?;

    app.delete(format!("/admin/cargo/{}", cargo.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("success", "Cargo deleted.");
    assert!(Cargo::find(cargo.id).await?.is_none());

    let cargos = Cargo::factory().count(2).create().await?;
    let ids: Vec<i64> = cargos.iter().map(|cargo| cargo.id).collect();
    app.delete("/admin/cargo/bulk-destroy")
        .acting_as(&admin)
        .from("/admin/cargo")
        .json(json!({ "ids": ids }))
        .await
        .assert_session_has("success", "2 cargos deleted.");
    assert_eq!(Cargo::query().count().await?, 0);

    app.delete("/admin/cargo/bulk-destroy")
        .acting_as(&admin)
        .json(json!({ "ids": [999_999] }))
        .await
        .assert_invalid(&["ids.0"]);

    Ok(())
}

// ---------------------------------------------------------------- depot

#[laravel::test]
async fn admins_install_depot_entries_once(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    app.post("/admin/depot/minecraft-paper/install")
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("success", "Minecraft: Paper installed from depot.");

    let cargo = cargo_by_slug("minecraft-paper").await?.expect("the cargo should exist");
    assert_eq!(cargo.name, "Minecraft: Paper");
    assert_eq!(cargo.source_type, "native");
    assert_eq!(
        cargo.install_container.as_deref(),
        Some("ghcr.io/skyportsh/installers:debian")
    );
    assert!(!cargo.definition["variables"].as_array().is_none_or(Vec::is_empty));
    assert!(!cargo.requires_privileged);

    app.post("/admin/depot/minecraft-paper/install")
        .acting_as(&admin)
        .await
        .assert_session_has("success", "Minecraft: Paper is already installed.");
    assert_eq!(
        Cargo::query().filter(Cargo::slug.eq("minecraft-paper")).count().await?,
        1
    );

    app.post("/admin/depot/does-not-exist/install")
        .acting_as(&admin)
        .from("/admin/cargo")
        .await
        .assert_redirect_back_with_errors(&["key"])
        .assert_session_has("errors.default.key.0", "That depot entry does not exist.");

    Ok(())
}

#[laravel::test]
async fn the_depot_lists_installed_entries(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    app.get("/admin/depot")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .component("admin/depot")
        .has_count("items", 20)
        .equals("items.6.key", "minecraft-vanilla")
        .equals("items.6.slug", "minecraft-vanilla")
        .equals("items.6.docker_image_count", 6)
        .equals("items.6.installed", Value::Null);

    app.post("/admin/depot/game-rust/install")
        .acting_as(&admin)
        .await
        .assert_redirect();
    let cargo = cargo_by_slug("rust").await?.expect("the cargo should exist");

    app.get("/admin/depot")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("items.14.key", "game-rust")
        .equals("items.14.installed.id", cargo.id)
        .equals("items.14.installed.version", 1);

    Ok(())
}

#[laravel::test]
async fn proxy_and_mod_loader_entries_install(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    for (key, stop, needs_eula) in [
        ("minecraft-velocity", "shutdown", false),
        ("minecraft-bungeecord", "end", false),
        ("minecraft-fabric", "stop", true),
        ("minecraft-neoforge", "stop", true),
    ] {
        app.post(format!("/admin/depot/{key}/install"))
            .acting_as(&admin)
            .await
            .assert_redirect();

        let cargo = cargo_by_slug(key).await?.expect("the cargo should exist");
        assert_eq!(cargo.config_stop.as_deref(), Some(stop), "{key}");
        let features = cargo.features.clone().unwrap_or_default();
        assert_eq!(
            features
                .as_array()
                .is_some_and(|features| features.contains(&json!("eula"))),
            needs_eula,
            "{key}"
        );
        assert!(
            cargo
                .install_script
                .as_deref()
                .unwrap_or_default()
                .starts_with("#!/bin/bash")
        );
        let files: Value = serde_json::from_str(cargo.config_files.as_deref().unwrap_or_default())?;
        assert!(files.is_object() || files.is_array(), "{key}");
        let startup: Value = serde_json::from_str(cargo.config_startup.as_deref().unwrap_or_default())?;
        assert!(startup.get("done").is_some(), "{key}");
    }

    Ok(())
}

#[laravel::test]
async fn depot_cargo_is_removed_only_without_servers(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    app.delete("/admin/depot/runtime-nodejs")
        .acting_as(&admin)
        .await
        .assert_session_has("success", "Node.js Generic is not installed.");

    app.post("/admin/depot/runtime-nodejs/install")
        .acting_as(&admin)
        .await
        .assert_redirect();
    assert!(cargo_by_slug("nodejs-generic").await?.is_some());
    app.delete("/admin/depot/runtime-nodejs")
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("success", "Node.js Generic removed.");
    assert!(cargo_by_slug("nodejs-generic").await?.is_none());

    app.post("/admin/depot/runtime-python/install")
        .acting_as(&admin)
        .await
        .assert_redirect();
    let cargo = cargo_by_slug("python-generic").await?.expect("the cargo should exist");
    let cargo_id = cargo.id;
    Server::factory()
        .state(move |server, _| server.cargo_id(cargo_id))
        .create()
        .await?;

    app.delete("/admin/depot/runtime-python")
        .acting_as(&admin)
        .from("/admin/cargo")
        .await
        .assert_redirect_back_with_errors(&["key"])
        .assert_session_has(
            "errors.default.key.0",
            "Python Generic is used by 1 server. Remove them first.",
        );
    assert!(cargo_by_slug("python-generic").await?.is_some());

    app.delete("/admin/depot/nope")
        .acting_as(&admin)
        .from("/admin/cargo")
        .await
        .assert_redirect_back_with_errors(&["key"]);

    Ok(())
}

// ---------------------------------------------------------------- record page

#[laravel::test]
async fn admins_see_a_cargo_record_page(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let cargo = Cargo::factory().create().await?;
    let cargo_id = cargo.id;
    let server = Server::factory()
        .state(move |server, _| server.cargo_id(cargo_id))
        .create()
        .await?;
    Server::factory().create().await?;

    app.get(format!("/admin/cargo/{}?tab=variables", cargo.id))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/cargo/show")
        .equals("cargo.id", cargo.id)
        .equals("cargo.name", cargo.name.as_str())
        .has("cargo.definition")
        .equals("tab", "variables")
        .has_count("servers", 1)
        .equals("servers.0.id", server.id)
        .has("servers.0.owner.name")
        .has("servers.0.node");

    app.get(format!("/admin/cargo/{}?tab=nope", cargo.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("tab", "overview");

    app.get(format!("/admin/cargo/{}", cargo.id))
        .acting_as(&user().await?)
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn deleting_cargo_from_its_page_returns_to_the_list(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let cargo = Cargo::factory().create().await?;

    app.delete(format!("/admin/cargo/{}", cargo.id))
        .acting_as(&admin)
        .from(&format!("/admin/cargo/{}?tab=danger", cargo.id))
        .await
        .assert_redirect_to("/admin/cargo")
        .assert_session_has("success", "Cargo deleted.");
    assert!(Cargo::find(cargo.id).await?.is_none());

    Ok(())
}
