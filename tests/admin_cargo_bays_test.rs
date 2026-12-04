//! Cargo bays: groups of cargo (Pterodactyl's nests), and the depot filing cargo into them.

use app::models::{Cargo, CargoBay, Server};
use app::testing::{admin, user};
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::Value;

async fn bay_named(name: &'static str) -> laravel::Result<CargoBay> {
    CargoBay::factory().state(move |bay, _| bay.name(name)).create().await
}

async fn cargo_in(bay: &CargoBay) -> laravel::Result<Cargo> {
    let mut cargo = Cargo::factory().create().await?;
    update!(cargo {
        cargo_bay_id: Some(bay.id)
    })
    .await?;
    Ok(cargo)
}

async fn fresh(cargo: &Cargo) -> laravel::Result<Cargo> {
    Ok(Cargo::find(cargo.id).await?.expect("the cargo exists"))
}

#[laravel::test]
async fn non_admins_can_not_reach_cargo_bays(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let bay = CargoBay::factory().create().await?;

    app.get("/admin/cargo-bays").acting_as(&user).await.assert_forbidden();
    app.get(format!("/admin/cargo-bays/{}", bay.id))
        .acting_as(&user)
        .await
        .assert_forbidden();
    app.post("/admin/cargo-bays")
        .acting_as(&user)
        .form([("name", "Sneaky")])
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn admins_list_and_search_cargo_bays(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let minecraft = bay_named("Minecraft").await?;
    bay_named("Voice").await?;
    cargo_in(&minecraft).await?;
    cargo_in(&minecraft).await?;
    Cargo::factory().create().await?;

    app.get("/admin/cargo-bays")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/cargo-bays")
        .has_count("bays.data", 2)
        .equals("bays.data.0.name", "Minecraft")
        .equals("bays.data.0.cargo_count", 2)
        .equals("unfiled", 1);
    app.get("/admin/cargo-bays?search=voi")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("bays.data", 1)
        .equals("bays.data.0.name", "Voice")
        .equals("filters.search", "voi");

    Ok(())
}

#[laravel::test]
async fn admins_create_and_rename_cargo_bays(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    let response = app
        .post("/admin/cargo-bays")
        .acting_as(&admin)
        .form([("name", "Minecraft"), ("description", "Java servers")])
        .await;
    let bay = CargoBay::first_where(CargoBay::name.eq("Minecraft".to_owned()))
        .await?
        .expect("the bay was created");
    assert_eq!(bay.description.as_deref(), Some("Java servers"));
    response
        .assert_redirect_to(format!("/admin/cargo-bays/{}", bay.id))
        .assert_session_has("success", "Cargo bay created.");

    app.post("/admin/cargo-bays")
        .acting_as(&admin)
        .from("/admin/cargo-bays")
        .form([("name", "Minecraft")])
        .await
        .assert_redirect_back_with_errors(&["name"]);

    bay_named("Voice").await?;
    app.patch(format!("/admin/cargo-bays/{}", bay.id))
        .acting_as(&admin)
        .from(&format!("/admin/cargo-bays/{}", bay.id))
        .form([("name", "Voice")])
        .await
        .assert_redirect_back_with_errors(&["name"]);
    app.patch(format!("/admin/cargo-bays/{}", bay.id))
        .acting_as(&admin)
        .form([("name", "Minecraft"), ("description", "")])
        .await
        .assert_session_has("success", "Cargo bay updated.");
    app.patch(format!("/admin/cargo-bays/{}", bay.id))
        .acting_as(&admin)
        .form([("name", "Minecraft: Java")])
        .await
        .assert_session_has("success", "Cargo bay updated.");
    let stored = CargoBay::find(bay.id).await?.expect("the bay exists");
    assert_eq!(stored.name, "Minecraft: Java");

    Ok(())
}

#[laravel::test]
async fn admins_see_a_cargo_bays_record_page(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let bay = bay_named("Minecraft").await?;
    let other = bay_named("Games").await?;
    let paper = cargo_in(&bay).await?;
    let mut rust = cargo_in(&other).await?;
    update!(rust {
        name: "Alpha Rust".to_owned()
    })
    .await?;
    let loose = Cargo::factory()
        .state(|cargo, _| cargo.name("Beta Loose"))
        .create()
        .await?;
    let paper_id = paper.id;
    Server::factory()
        .state(move |server, _| server.cargo_id(paper_id))
        .create()
        .await?;

    app.get(format!("/admin/cargo-bays/{}?tab=cargo", bay.id))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/cargo-bays/show")
        .equals("bay.name", "Minecraft")
        .equals("bay.cargo_count", 1)
        .equals("tab", "cargo")
        .has_count("cargo", 1)
        .equals("cargo.0.id", paper.id)
        .equals("cargo.0.servers_count", 1)
        .has_count("available", 2)
        .equals("available.0.id", rust.id)
        .equals("available.0.bay", "Games")
        .equals("available.1.id", loose.id)
        .equals("available.1.bay", Value::Null);

    app.get(format!("/admin/cargo-bays/{}?tab=nope", bay.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("tab", "overview");

    Ok(())
}

#[laravel::test]
async fn only_empty_cargo_bays_can_be_deleted(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let bay = bay_named("Minecraft").await?;
    let cargo = cargo_in(&bay).await?;

    app.delete(format!("/admin/cargo-bays/{}", bay.id))
        .acting_as(&admin)
        .from(&format!("/admin/cargo-bays/{}", bay.id))
        .await
        .assert_redirect_back_with_errors(&["cargo_bay"]);
    assert!(CargoBay::find(bay.id).await?.is_some());

    app.put(format!("/admin/cargo/{}/bay", cargo.id))
        .acting_as(&admin)
        .form([("cargo_bay_id", "")])
        .await
        .assert_session_has("success", format!("{} removed from its bay.", cargo.name));
    assert_eq!(fresh(&cargo).await?.cargo_bay_id, None);

    app.delete(format!("/admin/cargo-bays/{}", bay.id))
        .acting_as(&admin)
        .from(&format!("/admin/cargo-bays/{}?tab=danger", bay.id))
        .await
        .assert_redirect_to("/admin/cargo-bays")
        .assert_session_has("success", "Cargo bay deleted.");
    assert!(CargoBay::find(bay.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn admins_move_cargo_between_bays(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let bay = bay_named("Minecraft").await?;
    let cargo = Cargo::factory().create().await?;

    app.put(format!("/admin/cargo/{}/bay", cargo.id))
        .acting_as(&admin)
        .form([("cargo_bay_id", bay.id.to_string())])
        .await
        .assert_session_has("success", format!("{} moved to its new bay.", cargo.name));
    assert_eq!(fresh(&cargo).await?.cargo_bay_id, Some(bay.id));

    app.get(format!("/admin/cargo/{}", cargo.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("cargo.cargo_bay_id", bay.id)
        .has_count("bays", 1)
        .equals("bays.0.name", "Minecraft");

    app.put(format!("/admin/cargo/{}/bay", cargo.id))
        .acting_as(&admin)
        .from(&format!("/admin/cargo/{}", cargo.id))
        .form([("cargo_bay_id", "999999")])
        .await
        .assert_redirect_back_with_errors(&["cargo_bay_id"]);
    assert_eq!(fresh(&cargo).await?.cargo_bay_id, Some(bay.id));

    app.put(format!("/admin/cargo/{}/bay", cargo.id))
        .acting_as(&user().await?)
        .form([("cargo_bay_id", "")])
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn depot_cargo_lands_in_the_bay_for_its_category(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    // A bay already named like the category keeps its name; the depot's gets a suffix.
    bay_named("Voice").await?;

    for key in ["runtime-python", "runtime-nodejs", "voice-mumble"] {
        app.post(format!("/admin/depot/{key}/install"))
            .acting_as(&admin)
            .await
            .assert_redirect();
    }

    let runtimes = CargoBay::first_where(CargoBay::depot_category.eq("runtime".to_owned()))
        .await?
        .expect("the runtimes bay was created");
    assert_eq!(runtimes.name, "Runtimes");
    assert!(runtimes.description.is_some());
    let in_runtimes = Cargo::query()
        .filter(Cargo::cargo_bay_id.eq(runtimes.id))
        .count()
        .await?;
    assert_eq!(in_runtimes, 2);

    let voice = CargoBay::first_where(CargoBay::depot_category.eq("voice".to_owned()))
        .await?
        .expect("the voice bay was created");
    assert_eq!(voice.name, "Voice (depot)");
    assert_eq!(CargoBay::query().count().await?, 3);

    Ok(())
}
