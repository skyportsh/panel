//! Ports of `tests/Feature/Admin/{LocationsTest,AdminActivityTest,AdminSettingsTest,
//! AdminDashboardTest}.php` and the admin parts of `ThemeSecurityTest.php`.

use app::http::handlers::admin::settings::TestEmail;
use app::models::{AppSetting, Location, Node, Server, User, UserActivity};
use app::services::app_settings;
use app::testing::{admin, user};
use laravel::mail;
use laravel::model::update;
use laravel::testing::prelude::*;
use laravel::time::{SignedDuration, Timestamp};
use serde_json::json;

async fn setting(key: &str) -> laravel::Result<Option<String>> {
    Ok(AppSetting::query()
        .filter(AppSetting::key.eq(key))
        .value(AppSetting::value)
        .await?
        .flatten())
}

fn minutes_ago(minutes: i64) -> Timestamp {
    laravel::now().timestamp() - SignedDuration::from_mins(minutes)
}

#[laravel::test]
async fn non_admins_can_not_reach_admin_pages(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    for page in ["/admin", "/admin/locations", "/admin/activity", "/admin/settings"] {
        app.get(page).acting_as(&user).await.assert_forbidden();
    }
    app.patch("/admin/settings")
        .acting_as(&user)
        .form([("app_name", "Hacked")])
        .await
        .assert_forbidden();
    app.post("/admin/locations")
        .acting_as(&user)
        .form([("name", "Hack"), ("country", "Nowhere")])
        .await
        .assert_forbidden();

    Ok(())
}

// ---------------------------------------------------------------- locations

#[laravel::test]
async fn admins_see_and_search_locations(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let frankfurt = Location::factory()
        .state(|location, _| location.name("Frankfurt").country("Germany"))
        .create()
        .await?;
    Location::factory()
        .state(|location, _| location.name("London").country("United Kingdom"))
        .create()
        .await?;
    let location_id = frankfurt.id;
    Node::factory()
        .state(move |node, _| node.location_id(location_id))
        .create()
        .await?;

    app.get("/admin/locations")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/locations")
        .has_count("locations.data", 2)
        .has("filters");
    app.get("/admin/locations?search=Frank")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("locations.data", 1)
        .equals("locations.data.0.name", "Frankfurt")
        .equals("locations.data.0.nodes_count", 1)
        .equals("filters.search", "Frank");
    app.get("/admin/locations?search=united")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("locations.data", 1)
        .equals("locations.data.0.name", "London");

    Ok(())
}

#[laravel::test]
async fn the_locations_page_paginates(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    for number in 1..=11_i64 {
        let updated_at = minutes_ago(20 - number);
        Location::factory()
            .state(move |location, _| location.name(format!("Location {number}")).updated_at(Some(updated_at)))
            .create()
            .await?;
    }

    app.get("/admin/locations?page=2")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("locations.current_page", 2)
        .equals("locations.last_page", 2)
        .equals("locations.total", 11)
        .has_count("locations.data", 1)
        .equals("locations.data.0.name", "Location 1");

    Ok(())
}

#[laravel::test]
async fn admins_can_create_and_update_locations(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    app.post("/admin/locations")
        .acting_as(&admin)
        .form([("name", "Singapore"), ("country", "Singapore")])
        .await
        .assert_redirect()
        .assert_session_has("success", "Location created.");
    let location = Location::query()
        .filter(Location::name.eq("Singapore"))
        .first()
        .await?
        .expect("the location should exist");
    assert_eq!(location.country, "Singapore");

    app.post("/admin/locations")
        .acting_as(&admin)
        .from("/admin/locations")
        .form([("name", "Singapore"), ("country", "")])
        .await
        .assert_redirect_back_with_errors(&["name", "country"])
        .assert_session_has("errors.default.name.0", "That location name is already in use.")
        .assert_session_has("errors.default.country.0", "Please choose a country.");

    app.patch(format!("/admin/locations/{}", location.id))
        .acting_as(&admin)
        .form([("name", "Singapore Central"), ("country", "Singapore")])
        .await
        .assert_redirect()
        .assert_session_has("success", "Location updated.");
    assert_eq!(Location::find_or_fail(location.id).await?.name, "Singapore Central");

    // Its own name isn't a clash; another location's is.
    let other = Location::factory().create().await?;
    app.patch(format!("/admin/locations/{}", location.id))
        .acting_as(&admin)
        .from("/admin/locations")
        .form([("name", "Singapore Central"), ("country", "SG")])
        .await
        .assert_redirect_back_without_errors();
    app.patch(format!("/admin/locations/{}", location.id))
        .acting_as(&admin)
        .from("/admin/locations")
        .form([("name", other.name.as_str()), ("country", "SG")])
        .await
        .assert_redirect_back_with_errors(&["name"]);

    Ok(())
}

#[laravel::test]
async fn deleting_a_location_deletes_its_nodes(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let location = Location::factory().create().await?;
    let location_id = location.id;
    let node = Node::factory()
        .state(move |node, _| node.location_id(location_id))
        .create()
        .await?;

    app.delete(format!("/admin/locations/{}", location.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("success", "Location deleted.");

    assert!(Location::find(location.id).await?.is_none());
    assert!(Node::find(node.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn admins_can_bulk_delete_locations(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let locations = Location::factory().count(2).create().await?;
    let ids: Vec<i64> = locations.iter().map(|location| location.id).collect();

    app.delete("/admin/locations/bulk-destroy")
        .acting_as(&admin)
        .from("/admin/locations")
        .json(json!({ "ids": ids }))
        .await
        .assert_session_has("success", "2 locations deleted.");

    assert_eq!(Location::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn admins_see_a_locations_record_page(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let location = Location::factory()
        .state(|location, _| location.name("Frankfurt").country("Germany"))
        .create()
        .await?;
    let location_id = location.id;
    let node = Node::factory()
        .state(move |node, _| node.location_id(location_id).maintenance_mode(true))
        .create()
        .await?;
    let node_id = node.id;
    let server = Server::factory()
        .state(move |server, _| server.node_id(node_id))
        .create()
        .await?;
    Node::factory().create().await?;

    app.get(format!("/admin/locations/{}?tab=nodes", location.id))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/locations/show")
        .equals("location.name", "Frankfurt")
        .equals("location.nodes_count", 1)
        .equals("location.servers_count", 1)
        .equals("tab", "nodes")
        .has_count("nodes", 1)
        .equals("nodes.0.id", node.id)
        .equals("nodes.0.maintenance_mode", true)
        .equals("nodes.0.servers_count", 1)
        .equals("nodes.0.memory_allocated_mib", server.memory_mib);

    app.get(format!("/admin/locations/{}?tab=nope", location.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("tab", "overview");

    app.get(format!("/admin/locations/{}", location.id))
        .acting_as(&user().await?)
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn deleting_a_location_from_its_page_returns_to_the_list(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let location = Location::factory().create().await?;

    app.delete(format!("/admin/locations/{}", location.id))
        .acting_as(&admin)
        .from(&format!("/admin/locations/{}?tab=danger", location.id))
        .await
        .assert_redirect_to("/admin/locations")
        .assert_session_has("success", "Location deleted.");
    assert!(Location::find(location.id).await?.is_none());

    Ok(())
}

// ---------------------------------------------------------------- activity

#[laravel::test]
async fn admins_see_the_activity_page(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    app.get("/admin/activity")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/activity")
        .has("activities.data")
        .has("activities.links")
        .has("activities.current_page")
        .has("activities.last_page")
        .has("activities.total")
        .equals("filters.search", "")
        .equals("filters.type", "");

    Ok(())
}

#[laravel::test]
async fn the_activity_page_paginates(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let admin_id = admin.id;
    for number in 1..=21_i64 {
        let created_at = minutes_ago(30 - number);
        UserActivity::factory()
            .state(move |activity, _| {
                activity
                    .user_id(admin_id)
                    .action(format!("Activity {number}"))
                    .created_at(Some(created_at))
            })
            .create()
            .await?;
    }

    app.get("/admin/activity?page=2")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("activities.current_page", 2)
        .equals("activities.last_page", 2)
        .equals("activities.total", 21)
        .has_count("activities.data", 1)
        .equals("activities.data.0.action", "Activity 1")
        .equals("activities.data.0.user.email", admin.email.as_str());

    Ok(())
}

#[laravel::test]
async fn activity_filters_by_type_and_search(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let owner = user().await?;
    let owner_id = owner.id;
    let admin_id = admin.id;
    UserActivity::factory()
        .state(move |activity, _| {
            activity
                .user_id(owner_id)
                .action("Added server subuser")
                .route_name(Some("client.servers.users.store".to_owned()))
                .method("POST")
                .path("/server/1/users")
                .status_code(Some(302))
                .context(Some(json!({
                    "server_id": 1,
                    "server_name": "Alpha Node",
                    "target_email": "teammate@example.com",
                    "permissions": ["control.console", "file.read"],
                    "outcome": "created",
                    "admin_audit": { "target_user_id": null, "account_matched": false },
                })))
        })
        .create()
        .await?;
    UserActivity::factory()
        .state(move |activity, _| {
            activity
                .user_id(admin_id)
                .action("Updated panel settings")
                .route_name(Some("admin.settings.update".to_owned()))
                .method("PATCH")
                .path("/admin/settings")
                .status_code(Some(302))
        })
        .create()
        .await?;
    UserActivity::factory()
        .state(move |activity, _| {
            activity
                .user_id(owner_id)
                .action("Signed in")
                .route_name(Some("login.store".to_owned()))
        })
        .create()
        .await?;

    app.get("/admin/activity?type=subusers&search=teammate@example.com")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("filters.type", "subusers")
        .equals("filters.search", "teammate@example.com")
        .has_count("activities.data", 1)
        .equals("activities.data.0.action", "Added server subuser")
        .equals("activities.data.0.context.target_email", "teammate@example.com")
        .equals("activities.data.0.context.admin_audit.account_matched", false);

    for (kind, expected) in [
        ("admin", "Updated panel settings"),
        ("auth", "Signed in"),
        ("server", "Added server subuser"),
    ] {
        app.get(format!("/admin/activity?type={kind}"))
            .acting_as(&admin)
            .await
            .assert_inertia()
            .has_count("activities.data", 1)
            .equals("activities.data.0.action", expected);
    }
    app.get("/admin/activity?type=account")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("activities.data", 0);
    app.get(format!("/admin/activity?search={}", owner.email))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("activities.data", 2);
    app.get("/admin/activity?type=everything")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("activities.data", 3);

    Ok(())
}

// ---------------------------------------------------------------- settings

#[laravel::test]
async fn admins_see_the_settings(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let app_name = laravel::config().app.name.clone();

    app.get("/admin/settings")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/settings")
        .equals("settings.app_name", app_name.as_str())
        .equals("settings.announcement_icon", "megaphone")
        .equals("settings.sftp_ip_mode", app_settings::SFTP_IP_MODE_NODE_HOST)
        .equals("settings.theme", app_settings::DEFAULT_THEME)
        .equals("name", app_name.as_str())
        .equals("settings.two_factor_requirement", "none")
        .equals("mail.mailer", laravel::config().mail.default.as_str())
        .has("mail.from_address")
        .has("themes");

    Ok(())
}

#[laravel::test]
async fn admins_choose_who_must_use_two_factor(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let form = |requirement: &'static str| {
        [
            ("app_name", "Skyport"),
            ("sftp_ip_mode", "node_host"),
            ("two_factor_requirement", requirement),
        ]
    };

    app.patch("/admin/settings")
        .acting_as(&admin)
        .from("/admin/settings")
        .form(form("sometimes"))
        .await
        .assert_redirect_back_with_errors(&["two_factor_requirement"]);

    // Saved last: from here on this admin, who has no 2FA, is sent to set it up.
    app.patch("/admin/settings")
        .acting_as(&admin)
        .form(form("all"))
        .await
        .assert_session_has("success", "Settings updated.");
    assert_eq!(app_settings::current().await?.two_factor_requirement(), "all");

    Ok(())
}

#[laravel::test]
async fn admins_send_a_test_email_to_themselves(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let admin = admin().await?;
    let mailer = laravel::config().mail.default.clone();
    let expected = if matches!(mailer.as_str(), "log" | "array") {
        format!("The {mailer} mailer wrote the test email to the log instead of sending it.")
    } else {
        format!("Test email sent to {}.", admin.email)
    };

    app.post("/admin/settings/mail/test")
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("success", expected);
    mail.assert_sent_where::<TestEmail>(|sent| sent.has_to(&admin.email));

    app.post("/admin/settings/mail/test")
        .acting_as(&user().await?)
        .await
        .assert_forbidden();

    Ok(())
}

fn telemetry_forced_on() -> Application {
    app::testing::configure()
        .with_env("SKYPORT_TELEMETRY_ENABLED", " On ")
        .create()
}

fn telemetry_forced_off() -> Application {
    app::testing::configure()
        .with_env("SKYPORT_TELEMETRY_ENABLED", "nope")
        .create()
}

#[laravel::test]
async fn telemetry_follows_the_stored_setting_without_an_override(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    app.get("/admin/settings")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("settings.telemetry_enabled", false);

    app_settings::set_telemetry_enabled(true).await?;
    app.get("/admin/settings")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("settings.telemetry_enabled", true);

    app_settings::set_telemetry_enabled(false).await?;
    app.get("/admin/settings")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("settings.telemetry_enabled", false);

    Ok(())
}

/// `SKYPORT_TELEMETRY_ENABLED` wins over the stored setting, read like PHP's
/// `FILTER_VALIDATE_BOOLEAN`.
#[laravel::test(app = telemetry_forced_on)]
async fn the_telemetry_override_turns_it_on(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    app_settings::set_telemetry_enabled(false).await?;

    app.get("/admin/settings")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("settings.telemetry_enabled", true);

    Ok(())
}

#[laravel::test(app = telemetry_forced_off)]
async fn the_telemetry_override_turns_it_off(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    app_settings::set_telemetry_enabled(true).await?;

    app.get("/admin/settings")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("settings.telemetry_enabled", false);

    Ok(())
}

#[laravel::test]
async fn admins_can_rename_the_panel(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    app.patch("/admin/settings")
        .acting_as(&admin)
        .from("/admin/settings")
        .form([("app_name", "Ether")])
        .await
        .assert_redirect()
        .assert_session_has("success", "Settings updated.");

    assert_eq!(setting(app_settings::APP_NAME_KEY).await?.as_deref(), Some("Ether"));
    app.get("/admin/users")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("name", "Ether");

    Ok(())
}

#[laravel::test]
async fn admins_can_set_the_announcement(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    app.patch("/admin/settings")
        .acting_as(&admin)
        .from("/admin/settings")
        .form([
            ("app_name", "Skyport"),
            ("announcement", "Scheduled maintenance tonight."),
            ("announcement_enabled", "1"),
            ("announcement_type", "warning"),
            ("announcement_dismissable", "1"),
            ("announcement_icon", "triangle-alert"),
        ])
        .await
        .assert_redirect_back_without_errors();

    assert_eq!(
        setting(app_settings::ANNOUNCEMENT_KEY).await?.as_deref(),
        Some("Scheduled maintenance tonight.")
    );
    assert_eq!(
        setting(app_settings::ANNOUNCEMENT_ENABLED_KEY).await?.as_deref(),
        Some("1")
    );
    assert_eq!(
        setting(app_settings::ANNOUNCEMENT_TYPE_KEY).await?.as_deref(),
        Some("warning")
    );
    assert_eq!(
        setting(app_settings::ANNOUNCEMENT_DISMISSABLE_KEY).await?.as_deref(),
        Some("1")
    );
    assert_eq!(
        setting(app_settings::ANNOUNCEMENT_ICON_KEY).await?.as_deref(),
        Some("triangle-alert")
    );

    app.get("/admin/settings")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("settings.announcement", "Scheduled maintenance tonight.")
        .equals("settings.announcement_enabled", true)
        .equals("settings.announcement_type", "warning")
        .equals("settings.announcement_dismissable", true)
        .equals("settings.announcement_icon", "triangle-alert")
        .equals("announcement", "Scheduled maintenance tonight.")
        .equals("announcementType", "warning")
        .equals("announcementDismissable", true)
        .equals("announcementIcon", "triangle-alert");

    // Leaving the icon out keeps it; unchecked boxes turn off.
    app.patch("/admin/settings")
        .acting_as(&admin)
        .from("/admin/settings")
        .form([("app_name", "Skyport")])
        .await
        .assert_redirect_back_without_errors();
    assert_eq!(
        setting(app_settings::ANNOUNCEMENT_ICON_KEY).await?.as_deref(),
        Some("triangle-alert")
    );
    assert_eq!(
        setting(app_settings::ANNOUNCEMENT_ENABLED_KEY).await?.as_deref(),
        Some("0")
    );
    assert_eq!(
        setting(app_settings::ANNOUNCEMENT_TYPE_KEY).await?.as_deref(),
        Some("information")
    );

    Ok(())
}

#[laravel::test]
async fn settings_are_validated(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    for (fields, field) in [
        (vec![("app_name", "")], "app_name"),
        (
            vec![("app_name", "Skyport"), ("announcement_icon", "invalid-icon")],
            "announcement_icon",
        ),
        (
            vec![("app_name", "Skyport"), ("sftp_ip_mode", "invalid_mode")],
            "sftp_ip_mode",
        ),
        (
            vec![("app_name", "Skyport"), ("allocations_limit", "101")],
            "allocations_limit",
        ),
        (
            vec![("app_name", "Skyport"), ("announcement_type", "loud")],
            "announcement_type",
        ),
    ] {
        app.patch("/admin/settings")
            .acting_as(&admin)
            .from("/admin/settings")
            .form(fields)
            .await
            .assert_redirect_back_with_errors(&[field]);
    }

    Ok(())
}

#[laravel::test]
async fn admins_can_set_allocations_and_the_sftp_mode(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    app.patch("/admin/settings")
        .acting_as(&admin)
        .from("/admin/settings")
        .form([
            ("app_name", "Skyport"),
            ("allocations_enabled", "1"),
            ("allocations_limit", "5"),
            ("sftp_ip_mode", app_settings::SFTP_IP_MODE_ALLOCATION_IP),
        ])
        .await
        .assert_redirect_back_without_errors();

    assert_eq!(
        setting(app_settings::ALLOCATIONS_ENABLED_KEY).await?.as_deref(),
        Some("1")
    );
    assert_eq!(
        setting(app_settings::ALLOCATIONS_LIMIT_KEY).await?.as_deref(),
        Some("5")
    );
    assert_eq!(
        setting(app_settings::SFTP_IP_MODE_KEY).await?.as_deref(),
        Some(app_settings::SFTP_IP_MODE_ALLOCATION_IP)
    );
    app.get("/admin/settings")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("settings.allocations_enabled", true)
        .equals("settings.allocations_limit", 5)
        .equals("settings.sftp_ip_mode", app_settings::SFTP_IP_MODE_ALLOCATION_IP);

    app.patch("/admin/settings")
        .acting_as(&admin)
        .from("/admin/settings")
        .form([
            ("app_name", "Skyport"),
            ("sftp_ip_mode", app_settings::SFTP_IP_MODE_NODE_HOST),
        ])
        .await
        .assert_redirect_back_without_errors();
    assert_eq!(
        setting(app_settings::SFTP_IP_MODE_KEY).await?.as_deref(),
        Some(app_settings::SFTP_IP_MODE_NODE_HOST)
    );

    Ok(())
}

#[laravel::test]
async fn admins_can_pick_the_panel_layout(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    app.get("/admin/settings")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("settings.layout", "sidebar")
        .equals("layout", "sidebar");

    app.patch("/admin/settings")
        .acting_as(&admin)
        .from("/admin/settings")
        .form([("app_name", "Skyport"), ("layout", "legacy")])
        .await
        .assert_redirect_back_without_errors();

    assert_eq!(setting(app_settings::LAYOUT_KEY).await?.as_deref(), Some("legacy"));
    app.get("/admin/settings")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("settings.layout", "legacy")
        .equals("layout", "legacy");

    // Leaving the layout out keeps it, and an unknown one is refused.
    app.patch("/admin/settings")
        .acting_as(&admin)
        .from("/admin/settings")
        .form([("app_name", "Skyport")])
        .await
        .assert_redirect_back_without_errors();
    assert_eq!(setting(app_settings::LAYOUT_KEY).await?.as_deref(), Some("legacy"));

    app.patch("/admin/settings")
        .acting_as(&admin)
        .from("/admin/settings")
        .form([("app_name", "Skyport"), ("layout", "fancy")])
        .await
        .assert_redirect_back_with_errors(&["layout"]);
    assert_eq!(setting(app_settings::LAYOUT_KEY).await?.as_deref(), Some("legacy"));

    Ok(())
}

#[laravel::test]
async fn only_known_themes_can_be_chosen(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    for theme in [
        "../../composer",
        "../composer",
        "..\\..\\composer",
        "themes/magma",
        "magma.json",
        "nonexistent-theme",
        "MAGMA",
        "mag\0ma",
        "magma; } body { display: none",
    ] {
        app.patch("/admin/settings")
            .acting_as(&admin)
            .from("/admin/settings")
            .json(json!({ "app_name": "Skyport", "theme": theme }))
            .await
            .assert_invalid(&["theme"]);
    }
    assert_eq!(setting(app_settings::THEME_KEY).await?, None);

    for (theme, stored) in [
        (json!("catppuccin"), "catppuccin"),
        (json!("1994"), "1994"),
        (json!("github-blue"), "github-blue"),
        (json!(null), app_settings::DEFAULT_THEME),
    ] {
        app.patch("/admin/settings")
            .acting_as(&admin)
            .from("/admin/settings")
            .json(json!({ "app_name": "Skyport", "theme": theme }))
            .await
            .assert_redirect_back_without_errors();
        assert_eq!(setting(app_settings::THEME_KEY).await?.as_deref(), Some(stored));
    }

    Ok(())
}

// ---------------------------------------------------------------- dashboard

#[laravel::test]
async fn the_dashboard_shows_recent_signups_and_totals(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-04-06T12:00:00Z".parse::<Timestamp>().unwrap());
    let now = laravel::now().timestamp();
    let mut admin = admin().await?;
    update!(admin {
        created_at: Some(now - SignedDuration::from_hours(24 * 40))
    })
    .await?;
    for days_ago in [1_i64, 0, 31] {
        let created_at = now - SignedDuration::from_hours(24 * days_ago);
        User::factory()
            .state(move |user, _| user.created_at(Some(created_at)))
            .create()
            .await?;
    }
    let server = Server::factory().create().await?;

    let response = app.get("/admin").acting_as(&admin).await;
    response
        .assert_ok()
        .assert_inertia()
        .component("admin/dashboard")
        .equals("recentUsersTotal", 3)
        .has_count("recentUsers", 30)
        .equals("recentUsers.28.amount", 1)
        .equals("recentUsers.29.amount", 2)
        .equals("recentUsers.29.day", "Apr 6")
        .equals("recentUsers.0.day", "Mar 8")
        .has_count("recentServers", 30)
        .equals("recentServersTotal", 1)
        .equals("totalNodes", 1)
        .has_count("nodes", 1)
        .equals("nodes.0.servers_count", 1)
        .equals("totalMemoryMib", server.memory_mib)
        .equals("totalDiskMib", server.disk_mib)
        .equals("version", app::config::Skyport::current().version())
        .has("commit")
        .equals("usersTrendText", "Signups picking up")
        .equals("serversTrendText", "Provisioning picking up");

    Ok(())
}
