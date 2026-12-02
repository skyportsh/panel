//! Ports of `ServerSettingsTest` and the settings cases of `ServerSubuserPermissionsTest`.

mod client_support;

use app::models::Server;
use app::services::app_settings;
use app::testing::fake_daemon;
use client_support::*;
use laravel::http::client;
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::json;

fn url(f: &Fixture, path: &str) -> String {
    format!("/server/{}/settings{path}", f.server.id)
}

#[laravel::test]
async fn server_owner_can_view_the_settings_page(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;

    app.get(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .component("server/settings")
        .equals("server.id", f.server.id)
        .equals("server.name", "Alpha")
        .equals("server.cargo.name", "Paper")
        .equals("server.effective_docker_image", "ghcr.io/java:21")
        .equals("server.effective_docker_image_label", "Java 21")
        .has_count("server.cargo.docker_images", 2)
        .equals(
            "server.cargo.docker_images.0",
            json!({ "image": "ghcr.io/java:17", "label": "Java 17" }),
        )
        .equals("server.node.online", false)
        .equals("server.sftp.port", f.node.sftp_port);

    Ok(())
}

#[laravel::test]
async fn settings_page_keeps_the_stored_docker_image_order(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let mut cargo = f.cargo.clone();
    update!(cargo {
        docker_images: Some(json!({ "Zulu": "img:z", "Alpha": "img:a", "Mike": "img:m" }))
    })
    .await?;

    app.get(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .equals(
            "server.cargo.docker_images",
            json!([
                { "image": "img:z", "label": "Zulu" },
                { "image": "img:a", "label": "Alpha" },
                { "image": "img:m", "label": "Mike" },
            ]),
        )
        .equals("server.effective_docker_image", "img:z")
        .equals("server.effective_docker_image_label", "Zulu");

    Ok(())
}

#[laravel::test]
async fn admin_and_settings_readers_can_view_the_settings_page(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let admin = app::testing::admin().await?;
    let reader = subuser(&f, &["settings.read"]).await?;
    let console = subuser(&f, &["console"]).await?;
    let stranger = app::testing::user().await?;

    app.get(url(&f, "")).acting_as(&admin).await.assert_ok();
    app.get(url(&f, "")).acting_as(&reader).await.assert_ok();
    app.get(url(&f, "")).acting_as(&console).await.assert_status(403);
    app.get(url(&f, "")).acting_as(&stranger).await.assert_status(403);

    Ok(())
}

#[laravel::test]
async fn server_owner_can_update_the_server_name(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(SYNC_URL, ok());

    app.patch(url(&f, "/general"))
        .acting_as(&f.owner)
        .json(json!({ "name": "Alpha Prime" }))
        .await
        .assert_redirect()
        .assert_session_has(
            "success",
            "Server settings updated. skyportd saved the new server state.",
        );

    assert_eq!(Server::find_or_fail(f.server.id).await?.name, "Alpha Prime");
    http.assert_sent(|request| {
        is_sync_of(request, &f.server)
            && request.has_header("authorization", &format!("Bearer {}", app::testing::DAEMON_TOKEN))
            && request.data()["server"]["name"] == "Alpha Prime"
    });

    app.patch(url(&f, "/general"))
        .acting_as(&f.owner)
        .json(json!({ "name": "" }))
        .await
        .assert_status(422)
        .assert_json_path("errors.name.0", "Please enter a server name.");
    app.patch(url(&f, "/general"))
        .acting_as(&f.owner)
        .json(json!({ "name": "a".repeat(256) }))
        .await
        .assert_invalid(&["name"]);

    Ok(())
}

#[laravel::test]
async fn failed_syncs_report_settings_updated_with_a_warning(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, client::response().status(500));

    app.patch(url(&f, "/general"))
        .acting_as(&f.owner)
        .json(json!({ "name": "Alpha Prime" }))
        .await
        .assert_session_has("success", "Settings updated.")
        .assert_session_has(
            "warning",
            "skyportd could not be updated automatically. This server will need to be synced later.",
        );
    app.patch(url(&f, "/startup"))
        .acting_as(&f.owner)
        .json(json!({ "docker_image": "ghcr.io/java:17" }))
        .await
        .assert_session_has("success", "Settings updated.")
        .assert_session_has(
            "warning",
            "skyportd could not be updated automatically. The new Docker image will be applied once this server can be synced again.",
        );

    Ok(())
}

#[laravel::test]
async fn server_owner_can_queue_a_new_docker_image_for_the_next_restart(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(SYNC_URL, ok());

    app.patch(url(&f, "/startup"))
        .acting_as(&f.owner)
        .json(json!({ "docker_image": "ghcr.io/java:17" }))
        .await
        .assert_redirect()
        .assert_session_has(
            "success",
            "Startup settings updated. The new Docker image is queued for the next restart.",
        );

    assert_eq!(
        Server::find_or_fail(f.server.id).await?.docker_image.as_deref(),
        Some("ghcr.io/java:17")
    );
    http.assert_sent(|request| {
        is_sync_of(request, &f.server) && request.data()["server"]["docker_image"] == "ghcr.io/java:17"
    });

    Ok(())
}

#[laravel::test]
async fn running_servers_are_told_to_restart_for_a_new_image(app: Application) -> laravel::Result<()> {
    let f = fixture_with_status("running").await?;
    let _http = fake_daemon().with(SYNC_URL, ok());

    app.patch(url(&f, "/startup"))
        .acting_as(&f.owner)
        .json(json!({ "docker_image": "ghcr.io/java:21" }))
        .await
        .assert_session_has(
            "success",
            "Startup settings updated. Restart the server to rebuild it with the new Docker image.",
        );

    Ok(())
}

#[laravel::test]
async fn startup_settings_reject_docker_images_outside_the_cargo_definition(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon();

    app.patch(url(&f, "/startup"))
        .acting_as(&f.owner)
        .json(json!({ "docker_image": "ghcr.io/java:not-allowed" }))
        .await
        .assert_status(422)
        .assert_json_path(
            "errors.docker_image.0",
            "Please choose a valid Docker image for this cargo.",
        );
    app.patch(url(&f, "/startup"))
        .acting_as(&f.owner)
        .json(json!({}))
        .await
        .assert_status(422)
        .assert_json_path("errors.docker_image.0", "Please choose a Docker image.");
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn server_settings_sftp_host_respects_sftp_ip_mode(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let expect_host = async |expected: &str| {
        app.get(url(&f, ""))
            .acting_as(&f.owner)
            .await
            .assert_ok()
            .assert_inertia()
            .equals("server.sftp.host", expected);
    };

    expect_host("node.example.com").await;
    app_settings::set_sftp_ip_mode(app_settings::SFTP_IP_MODE_ALLOCATION_IP).await?;
    expect_host("play.example.test").await;

    let mut allocation = f.allocation.clone();
    update!(allocation {
        ip_alias: Some("node.example.com".to_owned())
    })
    .await?;
    expect_host("203.0.113.10").await;

    update!(allocation {
        bind_ip: "0.0.0.0",
        ip_alias: None::<String>
    })
    .await?;
    expect_host("node.example.com").await;

    Ok(())
}

#[laravel::test]
async fn unauthorized_user_probing_startup_settings_with_invalid_docker_image_gets_403(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon();
    let stranger = app::testing::user().await?;
    let reader = subuser(&f, &["settings.read", "settings.rename"]).await?;

    for user in [&stranger, &reader] {
        app.patch(url(&f, "/startup"))
            .acting_as(user)
            .json(json!({ "docker_image": "ghcr.io/java:not-allowed" }))
            .await
            .assert_status(403);
    }
    app.patch(url(&f, "/general"))
        .acting_as(&stranger)
        .json(json!({ "name": "" }))
        .await
        .assert_status(403);
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn subusers_need_the_matching_settings_permission(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, ok());
    let renamer = subuser(&f, &["settings.rename"]).await?;
    let startup = subuser(&f, &["settings.startup"]).await?;

    app.patch(url(&f, "/general"))
        .acting_as(&startup)
        .json(json!({ "name": "Nope" }))
        .await
        .assert_status(403);
    app.patch(url(&f, "/startup"))
        .acting_as(&renamer)
        .json(json!({ "docker_image": "ghcr.io/java:17" }))
        .await
        .assert_status(403);
    app.patch(url(&f, "/general"))
        .acting_as(&renamer)
        .json(json!({ "name": "Renamed" }))
        .await
        .assert_status(302);
    app.patch(url(&f, "/startup"))
        .acting_as(&startup)
        .json(json!({ "docker_image": "ghcr.io/java:17" }))
        .await
        .assert_status(302);
    let server = Server::find_or_fail(f.server.id).await?;
    assert_eq!(
        (server.name.as_str(), server.docker_image.as_deref()),
        ("Renamed", Some("ghcr.io/java:17"))
    );

    Ok(())
}
