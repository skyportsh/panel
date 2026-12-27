//! Ports of `ServerFilesTest` and the file cases of `ServerSubuserPermissionsTest` (area B).

mod client_support;

use app::testing::fake_daemon;
use client_support::*;
use laravel::http::Method;
use laravel::http::client::{self, Attachment};
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::json;

fn listing() -> serde_json::Value {
    json!({
        "entries": [
            { "kind": "directory", "last_modified_at": 1_744_130_000, "name": "plugins", "path": "plugins", "permissions": "755", "size_bytes": null },
            { "kind": "file", "last_modified_at": 1_744_130_100, "name": "server.properties", "path": "server.properties", "permissions": "644", "size_bytes": 1024 },
        ],
        "parent_path": null,
        "path": "",
    })
}

#[laravel::test]
async fn server_owner_can_view_the_files_page(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(&server_url(&f, "/files*"), listing());

    app.get(format!("/server/{}/files?path=/plugins/", f.server.id))
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .component("server/files")
        .equals("server.id", f.server.id)
        .equals("server.cargo.name", "Paper")
        .equals("server.node.online", false)
        .equals("directory.entries.0.name", "plugins")
        .equals("directory.entries.1.size_bytes", 1024)
        .equals("directoryError", json!(null));

    http.assert_sent(|request| {
        request.method() == Method::GET
            && request.url().contains("/files?")
            && request.url().contains("path=plugins")
            && request.url().contains(&format!("uuid={NODE_UUID}"))
    });

    Ok(())
}

#[laravel::test]
async fn files_page_shows_daemon_errors_without_crashing(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(
        &server_url(&f, "/files*"),
        client::response()
            .status(503)
            .json(json!({ "message": "The daemon is offline." })),
    );

    app.get(format!("/server/{}/files", f.server.id))
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("directory", json!(null))
        .equals("directoryError", "The daemon is offline.");

    Ok(())
}

#[laravel::test]
async fn files_page_explains_unavailable_filesystems(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(
        &server_url(&f, "/files*"),
        client::sequence().push(client::failed_connection()).push(json!([1])),
    );

    for message in [
        "The daemon could not complete the filesystem request.",
        "The daemon returned an invalid filesystem response.",
    ] {
        app.get(format!("/server/{}/files", f.server.id))
            .acting_as(&f.owner)
            .await
            .assert_ok()
            .assert_inertia()
            .equals("directoryError", message);
    }

    let mut node = f.node.clone();
    update!(node {
        daemon_uuid: None::<String>
    })
    .await?;
    app.get(format!("/server/{}/files", f.server.id))
        .acting_as(&f.owner)
        .await
        .assert_inertia()
        .equals("directoryError", "The filesystem is not available for this server yet.");

    update!(node {
        daemon_uuid: Some(NODE_UUID.to_owned()),
        fqdn: "0.0.0.0"
    })
    .await?;
    app.get(format!("/server/{}/files", f.server.id))
        .acting_as(&f.owner)
        .await
        .assert_inertia()
        .equals("directoryError", "The node has an invalid FQDN.");

    Ok(())
}

#[laravel::test]
async fn server_owner_can_open_and_save_a_file(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(
        &server_url(&f, "/files/contents*"),
        json!({ "contents": "motd=Hello\n", "last_modified_at": 1, "path": "server.properties", "permissions": "644", "size_bytes": 11 }),
    );
    let url = format!("/api/client/servers/{}/files/contents", f.server.id);

    app.get(format!("{url}?path=server.properties"))
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .await
        .assert_ok()
        .assert_json(json!({ "contents": "motd=Hello\n", "path": "server.properties" }));

    app.put(&url)
        .acting_as(&f.owner)
        .json(json!({ "path": "server.properties", "contents": "  motd=Bye  \n\n" }))
        .await
        .assert_ok();
    http.assert_sent(|request| request.method() == Method::PUT && request.data()["contents"] == "  motd=Bye  \n\n");

    app.get(&url)
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .await
        .assert_status(422)
        .assert_invalid(&["path"]);
    app.get(format!("{url}?path={}", "a".repeat(4097)))
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .await
        .assert_status(422)
        .assert_invalid(&["path"]);
    app.put(&url)
        .acting_as(&f.owner)
        .json(json!({ "path": "server.properties", "contents": "" }))
        .await
        .assert_status(422)
        .assert_invalid(&["contents"]);

    Ok(())
}

#[laravel::test]
async fn file_readers_can_download_an_attachment_with_its_original_name(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let reader = subuser(&f, &["file.read"]).await?;
    let http = fake_daemon().with(
        &server_url(&f, "/files/download*"),
        client::response().header("content-length", "6").body("PK\x03\x04\0\0"),
    );
    let response = app
        .get(format!(
            "/api/client/servers/{}/files/download?path=logs%2Fa%20%2B%20b.zip",
            f.server.id
        ))
        .acting_as(&reader)
        .await;
    response
        .assert_ok()
        .assert_download("a + b.zip")
        .assert_header("content-type", "application/octet-stream")
        .assert_header("content-length", "6")
        .assert_header("x-content-type-options", "nosniff")
        .assert_header("cache-control", "private, no-store");
    assert_eq!(response.text(), "PK\x03\x04\0\0");
    http.assert_sent(|request| {
        request.method() == Method::GET
            && request.url().contains("path=logs%2Fa+%2B+b.zip")
            && request.url().contains(&format!("uuid={NODE_UUID}"))
    });
    Ok(())
}

#[laravel::test]
async fn downloads_require_read_access_and_a_file_path_before_contacting_the_daemon(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let creator = subuser(&f, &["file.create"]).await?;
    let http = fake_daemon();
    let url = format!("/api/client/servers/{}/files/download", f.server.id);
    app.get(format!("{url}?path=archive.zip"))
        .acting_as(&creator)
        .await
        .assert_forbidden();
    for path in [String::new(), "a".repeat(4097)] {
        app.get(format!("{url}?path={path}"))
            .acting_as(&f.owner)
            .header("accept", "application/json")
            .await
            .assert_status(422)
            .assert_invalid(&["path"]);
    }
    http.assert_nothing_sent();
    Ok(())
}

#[laravel::test]
async fn failed_file_downloads_return_to_the_file_manager_with_a_warning(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(
        &server_url(&f, "/files/download*"),
        client::sequence()
            .push(client::response().status(404))
            .push(client::failed_connection()),
    );
    for warning in [
        "Could not download the file from the daemon.",
        "Could not connect to the daemon.",
    ] {
        app.get(format!(
            "/api/client/servers/{}/files/download?path=archive.zip",
            f.server.id
        ))
        .acting_as(&f.owner)
        .from(&format!("/server/{}/files", f.server.id))
        .await
        .assert_redirect_back()
        .assert_session_has("warning", warning);
    }
    Ok(())
}

#[laravel::test]
async fn server_owner_can_create_files_and_directories(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon()
        .with(
            &server_url(&f, "/files/directories"),
            json!({ "message": "Directory created.", "ok": true }),
        )
        .with(
            &server_url(&f, "/files"),
            json!({ "message": "File created.", "ok": true }),
        );
    let api = format!("/api/client/servers/{}/files", f.server.id);

    app.post(&api)
        .acting_as(&f.owner)
        .json(json!({ "path": "plugins", "name": "config.yml" }))
        .await
        .assert_status(201)
        .assert_json_path("message", "File created.");
    app.post(format!("{api}/directories"))
        .acting_as(&f.owner)
        .json(json!({ "name": "worlds" }))
        .await
        .assert_status(201)
        .assert_json_path("message", "Directory created.");
    http.assert_sent(|request| {
        request.url().ends_with("/files")
            && request.data()["name"] == "config.yml"
            && request.data()["path"] == "plugins"
    });
    http.assert_sent(|request| request.url().ends_with("/files/directories") && request.data()["path"] == "");

    app.post(&api)
        .acting_as(&f.owner)
        .json(json!({ "name": "../escape" }))
        .await
        .assert_status(422)
        .assert_invalid(&["name"]);
    app.post(format!("{api}/directories"))
        .acting_as(&f.owner)
        .json(json!({ "name": "a\\b" }))
        .await
        .assert_status(422)
        .assert_invalid(&["name"]);

    Ok(())
}

#[laravel::test]
async fn server_owner_can_delete_files(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(
        &server_url(&f, "/files"),
        json!({ "message": "Deleted 2 items.", "ok": true }),
    );
    let api = format!("/api/client/servers/{}/files", f.server.id);

    app.delete(&api)
        .acting_as(&f.owner)
        .json(json!({ "paths": ["a.txt", "logs"] }))
        .await
        .assert_ok()
        .assert_json_path("message", "Deleted 2 items.");
    http.assert_sent(|request| {
        request.method() == Method::DELETE && request.data()["paths"] == json!(["a.txt", "logs"])
    });

    app.delete(&api)
        .acting_as(&f.owner)
        .json(json!({ "paths": [] }))
        .await
        .assert_status(422)
        .assert_invalid(&["paths"]);

    Ok(())
}

#[laravel::test]
async fn server_owner_can_rename_move_copy_chmod_archive_extract_and_upload_files(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon()
        .with(
            &server_url(&f, "/files/rename"),
            json!({ "message": "Item renamed successfully.", "ok": true }),
        )
        .with(
            &server_url(&f, "/files/move"),
            json!({ "message": "Moved 1 item.", "ok": true }),
        )
        .with(
            &server_url(&f, "/files/copy"),
            json!({ "message": "Copied 1 item.", "ok": true }),
        )
        .with(
            &server_url(&f, "/files/permissions"),
            json!({ "message": "Permissions updated successfully.", "ok": true }),
        )
        .with(
            &server_url(&f, "/files/archive"),
            json!({ "message": "Archive created successfully.", "ok": true }),
        )
        .with(
            &server_url(&f, "/files/extract"),
            json!({ "message": "Archive extracted successfully.", "ok": true }),
        )
        .with(
            &server_url(&f, "/files/upload*"),
            client::response()
                .status(201)
                .json(json!({ "message": "File uploaded successfully.", "ok": true })),
        );
    let api = format!("/api/client/servers/{}/files", f.server.id);

    app.patch(format!("{api}/rename"))
        .acting_as(&f.owner)
        .json(json!({ "name": "paper.jar", "path": "server.jar" }))
        .await
        .assert_ok()
        .assert_json_path("message", "Item renamed successfully.");
    app.post(format!("{api}/move"))
        .acting_as(&f.owner)
        .json(json!({ "destination": "plugins", "paths": ["paper.jar"] }))
        .await
        .assert_ok()
        .assert_json_path("message", "Moved 1 item.");
    app.post(format!("{api}/copy"))
        .acting_as(&f.owner)
        .json(json!({ "destination": "plugins/backups", "paths": ["paper.jar"] }))
        .await
        .assert_ok()
        .assert_json_path("message", "Copied 1 item.");
    app.patch(format!("{api}/permissions"))
        .acting_as(&f.owner)
        .json(json!({ "paths": ["paper.jar"], "permissions": "0755" }))
        .await
        .assert_ok()
        .assert_json_path("message", "Permissions updated successfully.");
    app.post(format!("{api}/archive"))
        .acting_as(&f.owner)
        .json(json!({ "name": "plugins.zip", "path": "", "paths": ["plugins"] }))
        .await
        .assert_ok()
        .assert_json_path("message", "Archive created successfully.");
    app.post(format!("{api}/extract"))
        .acting_as(&f.owner)
        .json(json!({ "destination": "plugins", "path": "plugins.zip" }))
        .await
        .assert_ok()
        .assert_json_path("message", "Archive extracted successfully.");
    app.post(format!("{api}/upload"))
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .attach("file", Attachment::from_data(vec![7_u8; 64], "plugin.jar"))
        .form([("path", "plugins")])
        .await
        .assert_status(201)
        .assert_json_path("message", "File uploaded successfully.");

    http.assert_sent_count(7);
    http.assert_sent(|request| {
        request.url().contains("/files/upload?")
            && request.url().contains("name=plugin.jar")
            && request.url().contains("path=plugins")
            && request.url().contains("overwrite=true")
            && request.body() == [7_u8; 64]
    });
    http.assert_sent(|request| {
        request.url().ends_with("/files/permissions") && request.data()["permissions"] == "0755"
    });
    http.assert_sent(|request| request.url().ends_with("/files/extract") && request.data()["destination"] == "plugins");

    Ok(())
}

#[laravel::test]
async fn file_inputs_are_validated(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon();
    let api = format!("/api/client/servers/{}/files", f.server.id);

    for (method, path, body, field) in [
        ("PATCH", "/rename", json!({ "path": "a", "name": "x/y" }), "name"),
        ("PATCH", "/rename", json!({ "name": "y" }), "path"),
        ("POST", "/move", json!({ "paths": ["a"] }), "destination"),
        ("POST", "/copy", json!({ "destination": "b" }), "paths"),
        (
            "PATCH",
            "/permissions",
            json!({ "paths": ["a"], "permissions": "999" }),
            "permissions",
        ),
        (
            "PATCH",
            "/permissions",
            json!({ "paths": ["a"], "permissions": "7777" }),
            "permissions",
        ),
        ("PATCH", "/permissions", json!({ "paths": ["a"] }), "permissions"),
        ("POST", "/archive", json!({ "paths": ["a"], "name": "a/b.zip" }), "name"),
        ("POST", "/extract", json!({ "destination": "b" }), "path"),
    ] {
        let request = match method {
            "PATCH" => app.patch(format!("{api}{path}")),
            _ => app.post(format!("{api}{path}")),
        };
        request
            .acting_as(&f.owner)
            .json(body)
            .await
            .assert_status(422)
            .assert_invalid(&[field]);
    }
    app.post(format!("{api}/upload"))
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .form([("path", "plugins")])
        .await
        .assert_status(422)
        .assert_invalid(&["file"]);
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn daemon_failures_become_unprocessable_responses(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon()
        .with(
            &server_url(&f, "/files/rename"),
            client::response()
                .status(404)
                .json(json!({ "message": "The file does not exist." })),
        )
        .with(
            &server_url(&f, "/files/upload*"),
            client::response().status(507).json(json!({ "message": "" })),
        )
        .with(&server_url(&f, "/files/copy"), client::failed_connection());
    let api = format!("/api/client/servers/{}/files", f.server.id);

    app.patch(format!("{api}/rename"))
        .acting_as(&f.owner)
        .json(json!({ "name": "b", "path": "a" }))
        .await
        .assert_status(422)
        .assert_json(json!({ "message": "The file does not exist." }));
    app.post(format!("{api}/copy"))
        .acting_as(&f.owner)
        .json(json!({ "destination": "b", "paths": ["a"] }))
        .await
        .assert_status(422)
        .assert_json(json!({ "message": "The daemon could not complete the filesystem request." }));
    app.post(format!("{api}/upload"))
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .attach("file", Attachment::from_data(vec![1_u8; 4], "a.txt"))
        .await
        .assert_status(422)
        .assert_json(json!({ "message": "The file could not be uploaded to the server." }));

    let mut node = f.node.clone();
    update!(node {
        daemon_uuid: None::<String>
    })
    .await?;
    app.post(format!("{api}/upload"))
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .attach("file", Attachment::from_data(vec![1_u8; 4], "a.txt"))
        .await
        .assert_status(422)
        .assert_json(json!({ "message": "The filesystem is not available for this server yet." }));
    update!(node {
        daemon_uuid: Some(NODE_UUID.to_owned()),
        daemon_port: 0
    })
    .await?;
    app.post(format!("{api}/upload"))
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .attach("file", Attachment::from_data(vec![1_u8; 4], "a.txt"))
        .await
        .assert_status(422)
        .assert_json(json!({ "message": "The node has an invalid daemon port." }));

    Ok(())
}

#[laravel::test]
async fn uploads_without_a_daemon_body_report_success(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(&server_url(&f, "/files/upload*"), 204);

    app.post(format!("/api/client/servers/{}/files/upload", f.server.id))
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .attach("file", Attachment::from_data(vec![1_u8; 4], "a.txt"))
        .await
        .assert_status(201)
        .assert_json(json!({ "message": "File uploaded successfully.", "ok": true }));

    Ok(())
}

#[laravel::test]
async fn other_users_cannot_access_the_files_page(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let stranger = app::testing::user().await?;
    let http = fake_daemon();

    app.get(format!("/server/{}/files", f.server.id))
        .acting_as(&stranger)
        .await
        .assert_status(403);
    app.get(format!("/api/client/servers/{}/files/contents?path=a", f.server.id))
        .acting_as(&stranger)
        .header("accept", "application/json")
        .await
        .assert_status(403);
    app.post(format!("/api/client/servers/{}/files", f.server.id))
        .acting_as(&stranger)
        .json(json!({}))
        .await
        .assert_status(403);
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn granular_file_permissions_isolate_read_create_update_and_delete(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(&server_url(&f, "/files*"), ok());
    let api = format!("/api/client/servers/{}/files", f.server.id);
    let reader = subuser(&f, &["file.read"]).await?;
    let creator = subuser(&f, &["file.create"]).await?;
    let updater = subuser(&f, &["file.update"]).await?;
    let deleter = subuser(&f, &["file.delete"]).await?;
    let legacy = subuser(&f, &["files"]).await?;

    let page = |user| app.get(format!("/server/{}/files", f.server.id)).acting_as(user);
    let contents = |user| {
        app.get(format!("{api}/contents?path=a"))
            .acting_as(user)
            .header("accept", "application/json")
    };
    let create = |user| app.post(&api).acting_as(user).json(json!({ "name": "a" }));
    let save = |user| {
        app.put(format!("{api}/contents"))
            .acting_as(user)
            .json(json!({ "path": "a", "contents": "x" }))
    };
    let delete = |user| app.delete(&api).acting_as(user).json(json!({ "paths": ["a"] }));
    let copy = |user| {
        app.post(format!("{api}/copy"))
            .acting_as(user)
            .json(json!({ "paths": ["a"], "destination": "b" }))
    };
    let rename = |user| {
        app.patch(format!("{api}/rename"))
            .acting_as(user)
            .json(json!({ "path": "a", "name": "b" }))
    };

    page(&reader).await.assert_ok();
    contents(&reader).await.assert_ok();
    create(&reader).await.assert_status(403);
    save(&reader).await.assert_status(403);
    delete(&reader).await.assert_status(403);

    page(&creator).await.assert_status(403);
    create(&creator).await.assert_status(201);
    copy(&creator).await.assert_ok();
    rename(&creator).await.assert_status(403);

    save(&updater).await.assert_ok();
    rename(&updater).await.assert_ok();
    create(&updater).await.assert_status(403);

    delete(&deleter).await.assert_ok();
    contents(&deleter).await.assert_status(403);

    for request in [page(&legacy), contents(&legacy), save(&legacy), delete(&legacy)] {
        request.await.assert_successful();
    }
    create(&legacy).await.assert_status(201);

    Ok(())
}

#[laravel::test]
async fn upload_overwrite_requires_file_update(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(&server_url(&f, "/files/upload*"), ok());
    let creator = subuser(&f, &["file.read", "file.create"]).await?;
    let editor = subuser(&f, &["file.create", "file.update"]).await?;
    let url = format!("/api/client/servers/{}/files/upload", f.server.id);

    app.post(&url)
        .acting_as(&creator)
        .header("accept", "application/json")
        .attach("file", Attachment::from_data(vec![1_u8; 8], "plugin.jar"))
        .form([("path", "plugins")])
        .await
        .assert_status(201);
    http.assert_sent(|request| request.url().contains("/files/upload") && !request.url().contains("overwrite"));

    app.post(&url)
        .acting_as(&editor)
        .header("accept", "application/json")
        .attach("file", Attachment::from_data(vec![1_u8; 8], "plugin.jar"))
        .form([("path", "plugins")])
        .await
        .assert_status(201);
    http.assert_sent(|request| request.url().contains("&overwrite=true"));

    Ok(())
}

#[laravel::test]
async fn files_can_be_pulled_from_a_url_and_overwrite_requires_file_update(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(
        &server_url(&f, "/files/pull"),
        json!({ "message": "File downloaded successfully.", "ok": true }),
    );
    let reader = subuser(&f, &["file.read"]).await?;
    let creator = subuser(&f, &["file.read", "file.create"]).await?;
    let url = format!("/api/client/servers/{}/files/pull", f.server.id);

    app.post(&url)
        .acting_as(&f.owner)
        .json(json!({ "url": " https://example.com/paper.jar ", "path": "plugins", "name": "" }))
        .await
        .assert_status(201)
        .assert_json_path("message", "File downloaded successfully.");
    http.assert_sent(|request| {
        let body = request.data();
        request.url().ends_with("/files/pull")
            && body["url"] == "https://example.com/paper.jar"
            && body["path"] == "plugins"
            && body["name"].is_null()
            && body["overwrite"] == true
    });

    app.post(&url)
        .acting_as(&creator)
        .json(json!({ "url": "https://example.com/a.jar", "name": "b.jar" }))
        .await
        .assert_status(201);
    http.assert_sent(|request| {
        let body = request.data();
        body["name"] == "b.jar" && body["path"] == "" && body["overwrite"] == false
    });

    app.post(&url)
        .acting_as(&reader)
        .json(json!({ "url": "https://example.com/a.jar" }))
        .await
        .assert_forbidden();
    for (body, field) in [
        (json!({}), "url"),
        (json!({ "url": "ftp://example.com/a.jar" }), "url"),
        (
            json!({ "url": "https://example.com/a.jar", "name": "../a.jar" }),
            "name",
        ),
    ] {
        app.post(&url)
            .acting_as(&f.owner)
            .json(body)
            .await
            .assert_status(422)
            .assert_invalid(&[field]);
    }
    http.assert_sent_count(2);

    Ok(())
}

#[laravel::test]
async fn web_archive_route_is_throttled_per_user(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(&server_url(&f, "/files/archive"), ok());
    let url = format!("/api/client/servers/{}/files/archive", f.server.id);

    for _ in 0..10 {
        app.post(&url)
            .acting_as(&f.owner)
            .json(json!({ "name": "a.zip", "paths": ["a"] }))
            .await
            .assert_ok();
    }
    app.post(&url)
        .acting_as(&f.owner)
        .json(json!({ "name": "a.zip", "paths": ["a"] }))
        .await
        .assert_too_many_requests();

    // Reads never count against the mutation limiter.
    let _http = fake_daemon().with(&server_url(&f, "/files*"), listing());
    for _ in 0..3 {
        app.get(format!("/server/{}/files", f.server.id))
            .acting_as(&f.owner)
            .await
            .assert_ok();
    }

    Ok(())
}
