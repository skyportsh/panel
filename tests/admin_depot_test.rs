//! The depot page: the catalog, fetching the depot index, updating cargo installed from the depot,
//! the images' build history and the install and update history.

use app::models::{Cargo, CargoBay, DepotSnapshot, DepotUpdate};
use app::services::depot::DEFAULT_INDEX_URL;
use app::testing::{admin, user};
use laravel::http::client;
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

const BUILT_IN: &str = include_str!("../src/services/depot.json");
const PAPER: usize = 4;
const VANILLA: usize = 6;
const PAPER_STARTUP: &str = "java -Xms128M -XX:+UseG1GC -jar {{SERVER_JARFILE}}";

fn built_in_version(key: &str) -> i64 {
    let index: Value = serde_json::from_str(BUILT_IN).unwrap();
    index["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["key"] == key)
        .unwrap()["version"]
        .as_i64()
        .unwrap()
}

fn built_in_latest_change(key: &str) -> String {
    let index: Value = serde_json::from_str(BUILT_IN).unwrap();
    index["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["key"] == key)
        .unwrap()["changelog"][0]["changes"][0]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The built-in catalog as the depot would publish it, with Paper and Vanilla bumped by one
/// version and a build of the Java 21 image.
fn published_index() -> Value {
    let mut index: Value = serde_json::from_str(BUILT_IN).unwrap();
    index["commit"] = json!("0123456789abcdef0123456789abcdef01234567");
    index["generated_at"] = json!("2026-12-20T10:00:00Z");
    for key in ["minecraft-paper", "minecraft-vanilla"] {
        let item = index["items"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|item| item["key"] == key)
            .unwrap();
        let next_version = item["version"].as_i64().unwrap() + 1;
        item["version"] = json!(next_version);
        item["changelog"].as_array_mut().unwrap().insert(
            0,
            json!({ "version": next_version, "date": "2026-12-20", "changes": ["Use G1GC"] }),
        );
        if key == "minecraft-paper" {
            item["startup"] = json!(PAPER_STARTUP);
        }
    }
    let java = index["images"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|image| image["image"] == "ghcr.io/skyportsh/images:java_21")
        .unwrap();
    java["builds"] = json!([{
        "tag": "ghcr.io/skyportsh/images:java_21-2026-12-20",
        "digest": "sha256:aaaabbbbccccddddeeeeffff0000111122223333444455556666777788889999",
        "built_at": "2026-12-20T09:00:00Z",
        "commit": "0123456789abcdef0123456789abcdef01234567",
        "changes": ["Rebuilt on the latest base image and security updates."],
    }]);
    index
}

fn serve(index: Value) -> client::HttpFake {
    client::fake()
        .with("raw.githubusercontent.com/skyportsh/depot/*", index)
        .prevent_stray_requests()
}

async fn install(app: &Application, admin: &app::models::User, key: &str) -> laravel::Result<Cargo> {
    app.post(format!("/admin/depot/{key}/install"))
        .acting_as(admin)
        .from("/admin/depot")
        .await
        .assert_redirect();
    Ok(Cargo::first_where(Cargo::depot_key.eq(key.to_owned()))
        .await?
        .expect("the cargo should exist"))
}

#[laravel::test]
async fn admins_browse_the_built_in_catalog(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let paper_version = built_in_version("minecraft-paper");
    let paper_latest_change = built_in_latest_change("minecraft-paper");

    app.get("/admin/depot")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/depot")
        .equals("tab", "catalog")
        .equals("source.kind", "built-in")
        .equals("source.index_url", DEFAULT_INDEX_URL)
        .equals("source.checked_at", Value::Null)
        .has_count("categories", 4)
        .has_count("items", 20)
        .equals("items.4.key", "minecraft-paper")
        .equals("items.4.version", paper_version)
        .equals("items.4.update_available", false)
        .equals("items.4.changelog.0.changes.0", paper_latest_change)
        .has_count("history", 0);

    let response = app.get("/admin/depot?tab=images").acting_as(&admin).await;
    let page = response.assert_inertia();
    page.equals("tab", "images");
    let images = page.prop("images").and_then(Value::as_array).expect("a list of images");
    let java = images
        .iter()
        .find(|image| image["image"] == "ghcr.io/skyportsh/images:java_21")
        .expect("the Java 21 image");
    assert_eq!(java["builds"], json!([]));
    let users: Vec<&str> = java["used_by"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["key"].as_str())
        .collect();
    assert!(users.contains(&"minecraft-paper"), "{users:?}");

    Ok(())
}

#[laravel::test]
async fn installs_are_tracked_with_their_version(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let paper_version = built_in_version("minecraft-paper");

    let cargo = install(&app, &admin, "minecraft-paper").await?;
    assert_eq!(cargo.depot_version, Some(paper_version));
    let bay = CargoBay::find_or_fail(cargo.cargo_bay_id.expect("a bay")).await?;
    assert_eq!(bay.depot_category.as_deref(), Some("minecraft"));

    app.get("/admin/depot?tab=history")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("items.4.installed.id", cargo.id)
        .equals("items.4.installed.version", paper_version)
        .has_count("history", 1)
        .equals("history.0.action", "installed")
        .equals("history.0.cargo_id", cargo.id)
        .equals("history.0.cargo_name", "Minecraft: Paper")
        .equals("history.0.to_version", paper_version)
        .equals("history.0.from_version", Value::Null)
        .equals("history.0.user.id", admin.id);

    // Removing the cargo keeps the history, under the cargo's name.
    app.delete("/admin/depot/minecraft-paper")
        .acting_as(&admin)
        .from("/admin/depot")
        .await
        .assert_session_has("success", "Minecraft: Paper removed.");
    let history = DepotUpdate::query().get().await?;
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].cargo_id, None);
    assert_eq!(history[0].cargo_name, "Minecraft: Paper");

    Ok(())
}

#[laravel::test]
async fn checking_fetches_the_index_and_shows_updates(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let paper_version = built_in_version("minecraft-paper");
    let cargo = install(&app, &admin, "minecraft-paper").await?;
    let http = serve(published_index());

    app.post("/admin/depot/refresh")
        .acting_as(&admin)
        .from("/admin/depot")
        .await
        .assert_session_has("success", "Fetched the latest depot index.");
    http.assert_sent(|request| request.url() == DEFAULT_INDEX_URL);

    let response = app.get("/admin/depot?tab=updates").acting_as(&admin).await;
    let page = response.assert_inertia();
    page.equals("source.kind", "fetched")
        .equals("source.commit", "0123456789abcdef0123456789abcdef01234567")
        .equals("source.generated_at", "2026-12-20T10:00:00+00:00")
        .equals("source.error", Value::Null)
        .equals("items.4.installed.id", cargo.id)
        .equals("items.4.version", paper_version + 1)
        .equals("items.4.update_available", true)
        .has_count("items.4.pending_changes", 1)
        .equals("items.4.pending_changes.0.changes.0", "Use G1GC")
        // Vanilla has an update too, but isn't installed.
        .equals("items.6.update_available", false);
    assert!(page.prop("source.checked_at").is_some_and(Value::is_string));
    let images = page.prop("images").and_then(Value::as_array).unwrap();
    let java = images
        .iter()
        .find(|image| image["image"] == "ghcr.io/skyportsh/images:java_21")
        .unwrap();
    assert_eq!(java["builds"][0]["tag"], "ghcr.io/skyportsh/images:java_21-2026-12-20");

    // The cargo list shows how many updates wait.
    app.get("/admin/cargo")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("depot_updates", 1);

    // The same index again changes nothing.
    app.post("/admin/depot/refresh")
        .acting_as(&admin)
        .from("/admin/depot")
        .await
        .assert_session_has("success", "The depot index has not changed.");
    assert_eq!(DepotSnapshot::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn updates_keep_the_name_bay_and_privileged_setting(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let paper_version = built_in_version("minecraft-paper");
    let mut cargo = install(&app, &admin, "minecraft-paper").await?;
    let bay = CargoBay::factory().create().await?;
    update!(cargo {
        name: "Our Paper".to_owned(),
        requires_privileged: true,
        cargo_bay_id: Some(bay.id),
    })
    .await?;
    let _http = serve(published_index());
    app.post("/admin/depot/refresh")
        .acting_as(&admin)
        .await
        .assert_redirect();

    app.post(format!("/admin/depot/cargo/{}/update", cargo.id))
        .acting_as(&admin)
        .from("/admin/depot")
        .await
        .assert_session_has(
            "success",
            format!("Our Paper updated to version {}.", paper_version + 1),
        );

    let updated = Cargo::find_or_fail(cargo.id).await?;
    assert_eq!(updated.startup_command.as_deref(), Some(PAPER_STARTUP));
    assert_eq!(updated.name, "Our Paper");
    assert_eq!(updated.slug, "minecraft-paper");
    assert!(updated.requires_privileged);
    assert_eq!(updated.cargo_bay_id, Some(bay.id));
    assert_eq!(updated.depot_version, Some(paper_version + 1));
    assert_eq!(updated.definition["name"], "Our Paper");

    let history = DepotUpdate::query()
        .order_by(DepotUpdate::id.desc())
        .first()
        .await?
        .unwrap();
    assert_eq!(history.action, "updated");
    assert_eq!(history.from_version, Some(paper_version));
    assert_eq!(history.to_version, paper_version + 1);
    assert_eq!(history.user_id, Some(admin.id));
    assert_eq!(history.changes[0]["changes"], json!(["Use G1GC"]));

    app.post(format!("/admin/depot/cargo/{}/update", cargo.id))
        .acting_as(&admin)
        .from("/admin/depot")
        .await
        .assert_session_has("success", "Our Paper is up to date.");
    assert_eq!(DepotUpdate::query().count().await?, 2);

    // Cargo that didn't come from the depot has nothing to update.
    let own = Cargo::factory().create().await?;
    app.post(format!("/admin/depot/cargo/{}/update", own.id))
        .acting_as(&admin)
        .from("/admin/depot")
        .await
        .assert_redirect_back_with_errors(&["cargo"]);

    Ok(())
}

#[laravel::test]
async fn every_outdated_cargo_updates_at_once(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let paper = install(&app, &admin, "minecraft-paper").await?;
    let vanilla = install(&app, &admin, "minecraft-vanilla").await?;
    let rust = install(&app, &admin, "game-rust").await?;

    app.post("/admin/depot/update-all")
        .acting_as(&admin)
        .from("/admin/depot")
        .await
        .assert_session_has("success", "Every depot cargo is up to date.");

    let _http = serve(published_index());
    app.post("/admin/depot/refresh")
        .acting_as(&admin)
        .await
        .assert_redirect();
    app.post("/admin/depot/update-all")
        .acting_as(&admin)
        .from("/admin/depot")
        .await
        .assert_session_has("success", "Updated 2 cargo.");

    for (cargo, version) in [
        (paper, built_in_version("minecraft-paper") + 1),
        (vanilla, built_in_version("minecraft-vanilla") + 1),
        (rust, built_in_version("game-rust")),
    ] {
        assert_eq!(Cargo::find_or_fail(cargo.id).await?.depot_version, Some(version));
    }
    app.get("/admin/depot")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals(&format!("items.{PAPER}.update_available"), false)
        .equals(&format!("items.{VANILLA}.update_available"), false)
        .has_count("history", 5);

    Ok(())
}

#[laravel::test]
async fn a_failed_check_keeps_the_catalog_and_says_why(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    {
        let _http = client::fake()
            .with("raw.githubusercontent.com/*", client::response().status(500))
            .prevent_stray_requests();
        app.post("/admin/depot/refresh")
            .acting_as(&admin)
            .from("/admin/depot")
            .await
            .assert_redirect_back_with_errors(&["index_url"])
            .assert_session_has("errors.default.index_url.0", "The depot index answered with HTTP 500.");
    }
    app.get("/admin/depot")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("source.kind", "built-in")
        .equals("source.error", "The depot index answered with HTTP 500.");

    // A good index, then one in a format this panel can't read: the good one stays.
    {
        let _http = serve(published_index());
        app.post("/admin/depot/refresh")
            .acting_as(&admin)
            .await
            .assert_redirect();
    }
    let mut unreadable = published_index();
    unreadable["schema"] = json!(2);
    {
        let _http = serve(unreadable);
        app.post("/admin/depot/refresh")
            .acting_as(&admin)
            .from("/admin/depot")
            .await
            .assert_redirect_back_with_errors(&["index_url"]);
    }
    let mut broken = published_index();
    broken["items"][0]["install_script"] = json!(null);
    broken["items"][0]["startup"] = json!("");
    {
        let _http = serve(broken);
        app.post("/admin/depot/refresh")
            .acting_as(&admin)
            .from("/admin/depot")
            .await
            .assert_redirect_back_with_errors(&["index_url"]);
    }
    let response = app.get("/admin/depot").acting_as(&admin).await;
    let page = response.assert_inertia();
    page.equals("source.kind", "fetched")
        .equals("items.4.version", built_in_version("minecraft-paper") + 1);
    assert!(
        page.prop("source.error")
            .and_then(Value::as_str)
            .is_some_and(|error| error.contains("minecraft-bungeecord")),
        "{:?}",
        page.prop("source.error")
    );

    Ok(())
}

#[laravel::test]
async fn admins_choose_where_the_index_comes_from(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    for url in ["http://depot.example.com/index.json", "not a url"] {
        app.patch("/admin/depot/settings")
            .acting_as(&admin)
            .from("/admin/depot")
            .form([("index_url", url)])
            .await
            .assert_redirect_back_with_errors(&["index_url"]);
    }

    app.patch("/admin/depot/settings")
        .acting_as(&admin)
        .from("/admin/depot")
        .form([("index_url", "https://depot.example.com/index.json")])
        .await
        .assert_session_has("success", "Depot settings updated.");
    let http = client::fake()
        .with("depot.example.com/*", published_index())
        .prevent_stray_requests();
    app.post("/admin/depot/refresh")
        .acting_as(&admin)
        .from("/admin/depot")
        .await
        .assert_session_has("success", "Fetched the latest depot index.");
    http.assert_sent(|request| request.url() == "https://depot.example.com/index.json");

    // Redirects are not followed.
    drop(http);
    let _http = client::fake()
        .with(
            "depot.example.com/*",
            client::response()
                .status(302)
                .header("location", "https://elsewhere.example.com/"),
        )
        .prevent_stray_requests();
    app.post("/admin/depot/refresh")
        .acting_as(&admin)
        .from("/admin/depot")
        .await
        .assert_session_has("errors.default.index_url.0", "The depot index answered with HTTP 302.");

    app.patch("/admin/depot/settings")
        .acting_as(&admin)
        .from("/admin/depot")
        .form([("index_url", "")])
        .await
        .assert_session_has("success", "Depot settings updated.");
    app.get("/admin/depot")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("source.index_url", DEFAULT_INDEX_URL);

    Ok(())
}

#[laravel::test]
async fn cargo_installed_before_versions_is_tracked_as_version_one(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let mut cargo = install(&app, &admin, "minecraft-vanilla").await?;
    update!(cargo {
        depot_key: None,
        depot_version: None,
    })
    .await?;
    // A cargo with a depot slug that was imported by hand is left alone.
    Cargo::factory()
        .state(|cargo, _| cargo.name("Minecraft: Paper").slug("minecraft-paper"))
        .create()
        .await?;

    app.get("/admin/depot")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("items.6.installed.id", cargo.id)
        .equals("items.6.installed.version", 1)
        .equals("items.4.installed", Value::Null);
    assert_eq!(
        Cargo::find_or_fail(cargo.id).await?.depot_key.as_deref(),
        Some("minecraft-vanilla")
    );

    Ok(())
}

#[laravel::test]
async fn the_index_is_fetched_every_hour(app: Application) -> laravel::Result<()> {
    let listing = app.command("schedule:list --json").await;
    listing.assert_successful();
    assert!(listing.output().contains("depot:refresh"), "{}", listing.output());

    let _http = serve(published_index());
    app.command("depot:refresh").await.assert_successful();
    assert_eq!(DepotSnapshot::query().count().await?, 1);

    let _http = client::fake()
        .with("raw.githubusercontent.com/*", client::response().status(404))
        .prevent_stray_requests();
    app.command("depot:refresh").await.assert_failed();

    Ok(())
}

#[laravel::test]
async fn non_admins_can_not_reach_the_depot(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let cargo = Cargo::factory().create().await?;

    app.get("/admin/depot").acting_as(&user).await.assert_forbidden();
    app.post("/admin/depot/refresh")
        .acting_as(&user)
        .await
        .assert_forbidden();
    app.post("/admin/depot/update-all")
        .acting_as(&user)
        .await
        .assert_forbidden();
    app.post(format!("/admin/depot/cargo/{}/update", cargo.id))
        .acting_as(&user)
        .await
        .assert_forbidden();
    app.patch("/admin/depot/settings")
        .acting_as(&user)
        .form([("index_url", "https://evil.example.com/index.json")])
        .await
        .assert_forbidden();

    Ok(())
}
