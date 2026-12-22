//! The home page, the dashboard, the props every page shares, and the route manifest.

use app::models::{Server, ServerTransfer, ServerUser, User};
use app::testing::{admin, user};
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::json;

async fn server_for(owner: &User, name: &str) -> laravel::Result<Server> {
    let (owner_id, name) = (owner.id, name.to_owned());
    Server::factory()
        .state(move |server, _| server.user_id(owner_id).name(name.clone()))
        .create()
        .await
}

async fn share(server: &Server, user: &User, permissions: &[&str]) -> laravel::Result<ServerUser> {
    let (server_id, user_id, email, permissions) = (server.id, user.id, user.email.clone(), json!(permissions));
    ServerUser::factory()
        .state(move |subuser, _| {
            subuser
                .server_id(server_id)
                .user_id(user_id)
                .email(email.clone())
                .permissions(permissions.clone())
        })
        .create()
        .await
}

#[laravel::test]
async fn guests_are_redirected_to_the_login_page(app: Application) {
    app.get("/home").await.assert_redirect_to("/login");
}

#[laravel::test]
async fn users_only_see_their_own_servers(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let own = server_for(&user, "Owned Server").await?;
    server_for(&app::testing::user().await?, "Other Server").await?;

    app.get("/home")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("dashboard")
        .equals("filters.scope", "mine")
        .has_count("servers.data", 1)
        .equals("servers.data.0.id", own.id)
        .equals("servers.data.0.name", "Owned Server")
        .equals("servers.data.0.entry_url", format!("/server/{}/console", own.id));

    Ok(())
}

#[laravel::test]
async fn admins_can_toggle_to_all_servers_and_the_scope_is_remembered(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    server_for(&admin, "Mine").await?;
    server_for(&app::testing::user().await?, "Theirs").await?;

    app.get("/home")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("servers.data", 1);
    app.get("/home?scope=all")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("filters.scope", "all")
        .has_count("servers.data", 2);
    app.get("/home")
        .acting_as(&admin)
        .cookie("home_server_scope", "all")
        .await
        .assert_inertia()
        .equals("filters.scope", "all");

    Ok(())
}

#[laravel::test]
async fn searching_stays_within_the_users_servers(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let mut own = server_for(&user, "Minecraft Survival").await?;
    let node_id = own.node_id;
    let allocation = app::models::Allocation::factory()
        .state(move |allocation, _| {
            allocation
                .node_id(node_id)
                .bind_ip("203.0.113.10")
                .ip_alias(Some("play.example.test".to_owned()))
                .port(25565)
        })
        .create()
        .await?;
    update!(own {
        allocation_id: Some(allocation.id)
    })
    .await?;
    server_for(&user, "Valheim").await?;
    let stranger = User::factory()
        .state(|user, _| user.name("Minecraft Fan"))
        .create()
        .await?;
    server_for(&stranger, "Minecraft Creative").await?;

    app.get("/home?search=Minecraft")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("filters.search", "Minecraft")
        .has_count("servers.data", 1)
        .equals("servers.data.0.id", own.id)
        .equals("servers.data.0.allocation.bind_ip", "203.0.113.10")
        .equals("servers.data.0.allocation.ip_alias", "play.example.test")
        .equals("servers.data.0.allocation.port", 25565);

    Ok(())
}

#[laravel::test]
async fn admins_search_all_servers_by_name_or_owner(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let owner = User::factory()
        .state(|user, _| user.name("Alice Example"))
        .create()
        .await?;
    let by_owner = server_for(&owner, "Lobby").await?;
    let by_name = server_for(&app::testing::user().await?, "Alice Wonderland").await?;
    server_for(&app::testing::user().await?, "Unrelated").await?;

    app.get("/home?scope=all&search=Alice")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("servers.data", 2)
        .equals("servers.data.0.id", by_name.id)
        .equals("servers.data.1.id", by_owner.id)
        .equals("servers.data.1.user.name", "Alice Example")
        .equals("servers.data.1.is_owner", false)
        .equals("servers.data.1.can_console", true);

    Ok(())
}

#[laravel::test]
async fn non_admins_can_not_use_the_all_scope(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    server_for(&app::testing::user().await?, "Theirs").await?;

    app.get("/home?scope=all")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("filters.scope", "mine")
        .has_count("servers.data", 0);

    Ok(())
}

#[laravel::test]
async fn the_home_page_paginates(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    for index in 0..13 {
        server_for(&user, &format!("Server {index}")).await?;
    }

    app.get("/home?page=2")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("servers.current_page", 2)
        .equals("servers.total", 13);

    Ok(())
}

#[laravel::test]
async fn subusers_see_shared_servers_with_a_permission_appropriate_entry_url(app: Application) -> laravel::Result<()> {
    let owner = user().await?;
    let subuser = app::testing::user().await?;
    let files = server_for(&owner, "Files").await?;
    share(&files, &subuser, &["file.read"]).await?;

    app.get("/home")
        .acting_as(&subuser)
        .await
        .assert_inertia()
        .has_count("servers.data", 1)
        .equals("servers.data.0.is_owner", false)
        .equals("servers.data.0.can_console", false)
        .equals("servers.data.0.entry_url", format!("/server/{}/files", files.id))
        .has_count("serverSwitcher", 1)
        .equals("serverSwitcher.0.id", files.id);

    Ok(())
}

#[laravel::test]
async fn subusers_with_only_database_read_land_on_databases(app: Application) -> laravel::Result<()> {
    let owner = user().await?;
    let subuser = app::testing::user().await?;
    let server = server_for(&owner, "Databases").await?;
    share(&server, &subuser, &["database.read"]).await?;

    app.get("/home")
        .acting_as(&subuser)
        .await
        .assert_inertia()
        .equals("servers.data.0.entry_url", format!("/server/{}/databases", server.id));

    Ok(())
}

#[laravel::test]
async fn pages_share_the_common_props(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.get("/home")
        .acting_as(&user)
        .cookie("sidebar_state", "false")
        .await
        .assert_inertia()
        .equals("auth.user.id", user.id)
        .equals("auth.user.two_factor_enabled", false)
        .missing("auth.user.password")
        .equals("sidebarOpen", false)
        .equals("impersonating", false)
        .has("themeCSS")
        .equals("serverTransfer", serde_json::Value::Null)
        .equals("serverAccess", serde_json::Value::Null)
        .has("flash");

    app.get("/login")
        .await
        .assert_inertia()
        .equals("auth.user", serde_json::Value::Null)
        .equals("sidebarOpen", true);

    Ok(())
}

#[laravel::test]
async fn the_access_and_transfer_props_follow_the_server_in_the_path(_app: Application) -> laravel::Result<()> {
    let owner = user().await?;
    let subuser = app::testing::user().await?;
    let mut server = server_for(&owner, "Moving").await?;
    share(&server, &subuser, &["file.read"]).await?;
    let server_id = server.id;
    assert!(server.transfer_lock_state().await?.is_none());
    update!(server { status: "transferring" }).await?;
    let mut transfer = ServerTransfer::factory()
        .state(move |transfer, _| transfer.server_id(server_id))
        .create()
        .await?;
    update!(transfer {
        status: "transferring",
        progress: 40
    })
    .await?;

    let reloaded = Server::find_or_fail(server.id).await?;
    let lock = reloaded
        .transfer_lock_state()
        .await?
        .expect("an active transfer locks the server");
    assert_eq!(json!(lock), json!({ "status": "transferring", "progress": 40 }));

    let access = app::http::middleware::handle_inertia_requests::server_access(&subuser, server.id)
        .await?
        .expect("shared");
    assert_eq!(access["isOwner"], false);
    assert_eq!(access["permissions"], json!(["file.read"]));
    assert!(
        app::http::middleware::handle_inertia_requests::server_access(&admin().await?, server.id)
            .await?
            .is_some()
    );
    assert!(
        app::http::middleware::handle_inertia_requests::server_access(&app::testing::user().await?, server.id)
            .await?
            .is_none()
    );

    Ok(())
}

#[laravel::test]
async fn the_home_page_sorts_servers_by_name_and_creation_date(app: Application) -> laravel::Result<()> {
    use laravel::time::SignedDuration;

    let user = user().await?;
    let now = laravel::now().timestamp();
    let oldest = now - SignedDuration::from_hours(3);
    let middle = now - SignedDuration::from_hours(2);
    let newest = now - SignedDuration::from_hours(1);

    let charlie = Server::factory()
        .state(move |server, _| server.user_id(user.id).name("Charlie").created_at(Some(oldest)))
        .create()
        .await?;
    let alpha = Server::factory()
        .state(move |server, _| server.user_id(user.id).name("Alpha").created_at(Some(middle)))
        .create()
        .await?;
    let bravo = Server::factory()
        .state(move |server, _| server.user_id(user.id).name("Bravo").created_at(Some(newest)))
        .create()
        .await?;

    // Default sort is name_asc, and unknown sort values fall back to name_asc.
    for path in ["/home", "/home?sort=name_asc", "/home?sort=unknown"] {
        app.get(path)
            .acting_as(&user)
            .await
            .assert_ok()
            .assert_inertia()
            .equals("filters.sort", "name_asc")
            .equals("servers.data.0.id", alpha.id)
            .equals("servers.data.1.id", bravo.id)
            .equals("servers.data.2.id", charlie.id)
            .equals(
                "servers.data.0.created_at",
                app::support::time::iso8601_opt(alpha.created_at.as_ref()),
            );
    }

    app.get("/home?sort=name_desc")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("filters.sort", "name_desc")
        .equals("servers.data.0.id", charlie.id)
        .equals("servers.data.1.id", bravo.id)
        .equals("servers.data.2.id", alpha.id);

    app.get("/home?sort=created_desc")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("filters.sort", "created_desc")
        .equals("servers.data.0.id", bravo.id)
        .equals("servers.data.1.id", alpha.id)
        .equals("servers.data.2.id", charlie.id);

    app.get("/home?sort=created_asc")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("filters.sort", "created_asc")
        .equals("servers.data.0.id", charlie.id)
        .equals("servers.data.1.id", alpha.id)
        .equals("servers.data.2.id", bravo.id);

    // Remembered sort cookie applies when no query param is given, and query param overrides it.
    app.get("/home")
        .acting_as(&user)
        .cookie("home_server_sort", "created_desc")
        .await
        .assert_ok()
        .assert_inertia()
        .equals("filters.sort", "created_desc")
        .equals("servers.data.0.id", bravo.id)
        .equals("servers.data.1.id", alpha.id)
        .equals("servers.data.2.id", charlie.id);

    app.get("/home?sort=name_desc")
        .acting_as(&user)
        .cookie("home_server_sort", "created_desc")
        .await
        .assert_ok()
        .assert_inertia()
        .equals("filters.sort", "name_desc")
        .equals("servers.data.0.id", charlie.id)
        .equals("servers.data.1.id", bravo.id)
        .equals("servers.data.2.id", alpha.id);

    app.get("/home")
        .acting_as(&user)
        .cookie("home_server_sort", "unknown")
        .await
        .assert_ok()
        .assert_inertia()
        .equals("filters.sort", "name_asc");

    Ok(())
}

#[laravel::test]
async fn the_router_registers_every_manifest_route(app: Application) {
    assert_eq!(app::console::routes::missing_routes(&app), Vec::<String>::new());
}

const FRAMEWORK_ROUTES: [&str; 2] = ["/broadcasting/auth", "/_workflow/resume"];

#[laravel::test]
async fn every_registered_route_is_in_the_manifest(app: Application) {
    let unknown: Vec<String> = app
        .routes()
        .iter()
        .flat_map(|route| route.methods.iter().map(move |method| (method, &route.uri)))
        .filter(|(method, _)| *method != "ANY" && *method != "HEAD")
        // Registered by the framework itself.
        .filter(|(_, uri)| !FRAMEWORK_ROUTES.contains(&uri.as_str()))
        .filter(|(method, uri)| app::routes::spec_for(method, uri).is_none())
        .map(|(method, uri)| format!("{method} {uri}"))
        .collect();
    assert!(
        unknown.is_empty(),
        "routes missing from the route manifest: {unknown:?}"
    );
}
