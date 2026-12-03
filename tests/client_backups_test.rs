//! Ports of `ServerBackupsTest` and the backup cases of `ServerSubuserPermissionsTest`.

mod client_support;

use app::models::{Backup, Server};
use app::testing::fake_daemon;
use client_support::*;
use laravel::http::Method;
use laravel::http::client;
use laravel::model::update;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::json;

/// The fixture with a backup limit of 3, as the PHP tests set up.
async fn backup_fixture() -> laravel::Result<Fixture> {
    let f = fixture().await?;
    let mut server = f.server.clone();
    update!(server { backup_limit: 3 }).await?;
    Ok(Fixture { server, ..f })
}

async fn backup(f: &Fixture, status: &str) -> laravel::Result<Backup> {
    let (server_id, status) = (f.server.id, status.to_owned());
    Backup::factory()
        .state(move |backup, _| backup.server_id(server_id).status(status.clone()))
        .create()
        .await
}

async fn backups(f: &Fixture) -> laravel::Result<Vec<Backup>> {
    Backup::query()
        .filter(Backup::server_id.eq(f.server.id))
        .order_by(Backup::id)
        .get()
        .await
}

async fn set_limit(f: &Fixture, limit: i64) -> laravel::Result<()> {
    let mut server = f.server.clone();
    update!(server { backup_limit: limit }).await
}

fn url(f: &Fixture, path: &str) -> String {
    format!("/server/{}/backups{path}", f.server.id)
}

const BACKUPS_URL: &str = "node.example.com:2800/api/daemon/servers/*/backups";

#[laravel::test]
async fn server_owner_can_view_the_backups_page(app: Application) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    let made = backup(&f, "completed").await?;

    app.get(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .component("server/backups")
        .equals("server.id", f.server.id)
        .equals("server.backup_limit", 3)
        .has_count("backups", 1)
        .equals("backups.0.id", made.id)
        .equals("backups.0.uuid", made.uuid.to_string())
        .equals("backups.0.status", "completed")
        .equals("backups.0.size_bytes", made.size_bytes);

    Ok(())
}

#[laravel::test]
async fn backups_page_needs_backup_read(app: Application) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    let reader = subuser(&f, &["backup.read"]).await?;
    let console = subuser(&f, &["console"]).await?;
    let stranger = app::testing::user().await?;
    let admin = app::testing::admin().await?;

    app.get(url(&f, "")).acting_as(&reader).await.assert_ok();
    app.get(url(&f, "")).acting_as(&admin).await.assert_ok();
    app.get(url(&f, "")).acting_as(&console).await.assert_status(403);
    app.get(url(&f, "")).acting_as(&stranger).await.assert_status(403);

    Ok(())
}

#[laravel::test]
async fn server_owner_can_create_a_backup(app: Application) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    let http = fake_daemon().with(BACKUPS_URL, ok());

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(json!({ "name": "Before update" }))
        .await
        .assert_redirect()
        .assert_session_has("success", "Backup is being created.");

    let made = backups(&f).await?;
    assert_eq!(made.len(), 1);
    assert_eq!(
        (made[0].name.as_str(), made[0].status.as_str()),
        ("Before update", "creating")
    );
    http.assert_sent(|request| {
        request.method() == Method::POST
            && request.url() == server_url_https(&f, "/backups")
            && request.data()["action"] == "create"
            && request.data()["backup_id"] == made[0].id
            && request.data()["backup_uuid"] == made[0].uuid.to_string()
            && request.data()["backup_name"] == "Before update"
            && request.data()["protocol_version"] == 3
            && request.data()["uuid"] == NODE_UUID
    });

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(json!({ "name": "" }))
        .await
        .assert_status(422)
        .assert_json_path("errors.name.0", "Please enter a backup name.");

    Ok(())
}

fn server_url_https(f: &Fixture, path: &str) -> String {
    format!("https://{}", server_url(f, path))
}

#[laravel::test]
async fn backups_are_recorded_even_when_the_daemon_is_unreachable(app: Application) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    let _http = fake_daemon().with(BACKUPS_URL, client::failed_connection());

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(json!({ "name": "Offline" }))
        .await
        .assert_session_has("success", "Backup is being created.");

    let mut node = f.node.clone();
    update!(node {
        daemon_uuid: None::<String>
    })
    .await?;
    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(json!({ "name": "Unenrolled" }))
        .await
        .assert_session_has("success", "Backup is being created.");
    assert_eq!(backups(&f).await?.len(), 2);

    Ok(())
}

#[laravel::test]
async fn cannot_exceed_backup_limit(app: Application) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    let http = fake_daemon();
    for _ in 0..3 {
        backup(&f, "completed").await?;
    }

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(json!({ "name": "One too many" }))
        .await
        .assert_status(422)
        .assert_json_path("errors.name.0", "You have reached the backup limit of 3.");
    assert_eq!(backups(&f).await?.len(), 3);
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn cannot_create_backup_when_limit_is_0(app: Application) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    set_limit(&f, 0).await?;

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(json!({ "name": "Nope" }))
        .await
        .assert_status(422)
        .assert_json_path("errors.name.0", "Backups are disabled for this server.");

    Ok(())
}

#[laravel::test]
async fn restoring_and_creating_backups_count_toward_the_limit_while_failed_do_not(
    app: Application,
) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    let _http = fake_daemon().with(BACKUPS_URL, ok());
    backup(&f, "completed").await?;
    backup(&f, "completed").await?;
    backup(&f, "restoring").await?;

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(json!({ "name": "x" }))
        .await
        .assert_invalid(&["name"]);
    assert_eq!(backups(&f).await?.len(), 3);

    set_limit(&f, 5).await?;
    backup(&f, "creating").await?;
    backup(&f, "failed").await?;
    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(json!({ "name": "fifth" }))
        .await
        .assert_session_has("success", "Backup is being created.");
    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(json!({ "name": "sixth" }))
        .await
        .assert_invalid(&["name"]);

    Ok(())
}

#[laravel::test]
async fn cannot_bypass_backup_limit_by_restoring_an_existing_backup_before_creating_another(
    app: Application,
) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    let _http = fake_daemon().with(BACKUPS_URL, ok());
    set_limit(&f, 1).await?;
    let only = backup(&f, "completed").await?;

    app.post(url(&f, &format!("/{}/restore", only.id)))
        .acting_as(&f.owner)
        .await
        .assert_redirect()
        .assert_session_has("success", "Backup is being restored. Server files will be replaced.");
    assert_eq!(Backup::find_or_fail(only.id).await?.status, "restoring");

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(json!({ "name": "x" }))
        .await
        .assert_invalid(&["name"]);
    assert_eq!(backups(&f).await?.len(), 1);

    Ok(())
}

#[laravel::test]
async fn server_owner_can_restore_a_backup(app: Application) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    let http = fake_daemon().with(BACKUPS_URL, ok());
    let done = backup(&f, "completed").await?;

    app.post(url(&f, &format!("/{}/restore", done.id)))
        .acting_as(&f.owner)
        .await
        .assert_session_has("success", "Backup is being restored. Server files will be replaced.");
    assert_eq!(Backup::find_or_fail(done.id).await?.status, "restoring");
    http.assert_sent(|request| request.data()["action"] == "restore" && request.data()["backup_id"] == done.id);

    Ok(())
}

#[laravel::test]
async fn cannot_restore_backups_that_are_not_completed_or_not_this_servers(app: Application) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    let http = fake_daemon();
    let creating = backup(&f, "creating").await?;
    let restoring = backup(&f, "restoring").await?;
    let foreign = Backup::factory().create().await?;

    for (id, message) in [
        (creating.id, "This backup is not in a completed state."),
        (restoring.id, "This backup is not in a completed state."),
        (foreign.id, "This backup does not belong to this server."),
    ] {
        app.post(url(&f, &format!("/{id}/restore")))
            .acting_as(&f.owner)
            .header("accept", "application/json")
            .await
            .assert_status(422)
            .assert_json_path("message", message);
    }
    app.post(url(&f, "/999999/restore"))
        .acting_as(&f.owner)
        .await
        .assert_status(404);
    assert_eq!(Backup::find_or_fail(creating.id).await?.status, "creating");
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn server_owner_can_delete_a_backup(app: Application) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    let http = fake_daemon().with(BACKUPS_URL, ok());
    let done = backup(&f, "completed").await?;
    let failed = backup(&f, "failed").await?;

    for id in [done.id, failed.id] {
        app.delete(url(&f, &format!("/{id}")))
            .acting_as(&f.owner)
            .await
            .assert_redirect()
            .assert_session_has("success", "Backup deleted.");
        assert!(Backup::find(id).await?.is_none());
    }
    http.assert_sent(|request| {
        request.data()["action"] == "delete" && request.data()["backup_uuid"] == done.uuid.to_string()
    });

    Ok(())
}

#[laravel::test]
async fn cannot_delete_an_active_creating_or_restoring_backup(app: Application) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    let foreign = Backup::factory().create().await?;

    for status in ["creating", "restoring"] {
        let active = backup(&f, status).await?;
        app.delete(url(&f, &format!("/{}", active.id)))
            .acting_as(&f.owner)
            .header("accept", "application/json")
            .await
            .assert_status(422)
            .assert_json_path(
                "message",
                "Cannot delete a backup while it is being created or restored.",
            );
        assert!(Backup::find(active.id).await?.is_some());
    }
    app.delete(url(&f, &format!("/{}", foreign.id)))
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .await
        .assert_status(422)
        .assert_json_path("message", "This backup does not belong to this server.");

    Ok(())
}

#[laravel::test]
async fn can_delete_a_stale_in_progress_backup_after_timeout(app: Application) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    let _http = fake_daemon().with(BACKUPS_URL, ok());

    for status in ["creating", "restoring"] {
        let mut stale = backup(&f, status).await?;
        let long_ago = laravel::now().timestamp() - 31.minutes();
        update!(stale {
            updated_at: Some(long_ago)
        })
        .await?;

        app.delete(url(&f, &format!("/{}", stale.id)))
            .acting_as(&f.owner)
            .await
            .assert_session_has("success", "Backup deleted.");
        assert!(Backup::find(stale.id).await?.is_none());
    }

    Ok(())
}

#[laravel::test]
async fn backups_are_listed_on_the_page_newest_first(app: Application) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    let older = backup(&f, "completed").await?;
    let newer = backup(&f, "failed").await?;

    app.get(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_inertia()
        .has_count("backups", 2)
        .equals("backups.0.id", newer.id)
        .equals("backups.1.id", older.id);

    Ok(())
}

#[laravel::test]
async fn completed_backups_stream_from_the_daemon(app: Application) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    let done = backup(&f, "completed").await?;
    let mut done = done;
    update!(done { name: "nightly" }).await?;
    let http = fake_daemon().with(
        &format!("{}*", server_url(&f, &format!("/backups/{}/download", done.uuid))),
        client::response().body("archive-bytes"),
    );

    let response = app
        .get(url(&f, &format!("/{}/download", done.id)))
        .acting_as(&f.owner)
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
async fn failed_downloads_redirect_back_with_a_warning(app: Application) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    let done = backup(&f, "completed").await?;
    let download = url(&f, &format!("/{}/download", done.id));
    let pattern = format!("{}*", server_url(&f, &format!("/backups/{}/download", done.uuid)));

    let _http = fake_daemon().with(&pattern, client::response().status(404));
    app.get(&download)
        .acting_as(&f.owner)
        .await
        .assert_redirect()
        .assert_session_has("warning", "Could not download the backup from the daemon.");

    let _http = fake_daemon().with(&pattern, client::failed_connection());
    app.get(&download)
        .acting_as(&f.owner)
        .await
        .assert_session_has("warning", "Could not connect to the daemon.");

    let mut node = f.node.clone();
    update!(node {
        daemon_uuid: None::<String>
    })
    .await?;
    app.get(&download)
        .acting_as(&f.owner)
        .await
        .assert_session_has("warning", "Could not connect to the daemon.");

    Ok(())
}

#[laravel::test]
async fn only_this_servers_completed_backups_can_be_downloaded(app: Application) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    let http = fake_daemon();
    let creating = backup(&f, "creating").await?;
    let foreign = Backup::factory().create().await?;

    for (id, message) in [
        (creating.id, "This backup is not ready for download."),
        (foreign.id, "This backup does not belong to this server."),
    ] {
        app.get(url(&f, &format!("/{id}/download")))
            .acting_as(&f.owner)
            .header("accept", "application/json")
            .await
            .assert_status(422)
            .assert_json_path("message", message);
    }
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn subuser_backup_permissions_are_enforced(app: Application) -> laravel::Result<()> {
    let f = backup_fixture().await?;
    let _http = fake_daemon().with(BACKUPS_URL, ok()).with(
        &format!("{}*", server_url(&f, "/backups/*/download")),
        client::response().body("x"),
    );
    let reader = subuser(&f, &["backup.read"]).await?;
    let done = backup(&f, "completed").await?;
    let base = url(&f, "");
    let restore = url(&f, &format!("/{}/restore", done.id));
    let download = url(&f, &format!("/{}/download", done.id));
    let delete = url(&f, &format!("/{}", done.id));

    app.post(&base)
        .acting_as(&reader)
        .json(json!({ "name": "x" }))
        .await
        .assert_status(403);
    app.post(&base)
        .acting_as(&reader)
        .json(json!({}))
        .await
        .assert_status(403);
    app.post(&restore).acting_as(&reader).await.assert_status(403);
    app.get(&download).acting_as(&reader).await.assert_status(403);
    app.delete(&delete).acting_as(&reader).await.assert_status(403);

    let creator = subuser(&f, &["backup.create"]).await?;
    let downloader = subuser(&f, &["backup.download"]).await?;
    let restorer = subuser(&f, &["backup.restore"]).await?;
    let deleter = subuser(&f, &["backup.delete"]).await?;
    app.post(&base)
        .acting_as(&creator)
        .json(json!({ "name": "x" }))
        .await
        .assert_status(302);
    app.get(&download).acting_as(&downloader).await.assert_ok();
    app.post(&restore).acting_as(&restorer).await.assert_status(302);
    let mut done = Backup::find_or_fail(done.id).await?;
    update!(done { status: "completed" }).await?;
    app.delete(&delete).acting_as(&deleter).await.assert_status(302);

    assert!(Server::find(f.server.id).await?.is_some());

    Ok(())
}
