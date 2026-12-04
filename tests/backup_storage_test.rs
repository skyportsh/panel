//! S3 backup storage: the admin settings, the upload plan skyportd asks for, and the multipart
//! upload state the panel keeps for a backup.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use app::config::skyport::PROTOCOL_VERSION;
use app::models::{Allocation, Backup, Node, NodeCredential, Server};
use app::services::app_settings::{self, BackupSettings};
use app::services::panel_version;
use app::support::hashing::sha256_hex;
use app::testing::admin;
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

const UUID: &str = "550e8400-e29b-41d4-a716-446655440000";
const SECRET: &str = "daemon-secret";

/// A stand-in for an S3 endpoint: it answers every request with `200` and `body`, and keeps each
/// request line (`POST /bucket/key?uploads= HTTP/1.1`).
struct FakeS3 {
    port: u16,
    requests: Arc<Mutex<Vec<String>>>,
}

impl FakeS3 {
    fn start(body: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        let port = listener.local_addr().expect("the bound address").port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&requests);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let kept = Arc::clone(&kept);
                std::thread::spawn(move || {
                    let _ = answer(stream, &kept, body);
                });
            }
        });

        Self { port, requests }
    }

    fn endpoint(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

fn answer(stream: TcpStream, requests: &Mutex<Vec<String>>, body: &str) -> std::io::Result<()> {
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        if line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut ignored = vec![0; length];
    reader.read_exact(&mut ignored)?;
    requests.lock().unwrap().push(request_line.trim().to_owned());

    write!(
        writer,
        "HTTP/1.1 200 OK\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    writer.flush()
}

async fn use_s3(endpoint: &str) -> laravel::Result<()> {
    app_settings::set_backup_settings(&BackupSettings {
        driver: "s3",
        endpoint,
        region: "us-east-1",
        bucket: "backups",
        prefix: "panel",
        access_key: "AKIDEXAMPLE",
        secret_key: Some("wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY"),
        path_style: true,
    })
    .await
}

async fn s3_server() -> laravel::Result<Server> {
    let node = create!(Node::factory() {
        daemon_uuid: Some(UUID.to_owned()),
    })
    .await?;
    create!(NodeCredential::factory() {
        node: &node,
        daemon_secret_hash: Some(sha256_hex(SECRET.as_bytes())),
    })
    .await?;
    let allocation = create!(Allocation::factory() { node: &node }).await?;
    create!(Server::factory() {
        node: &node,
        allocation_id: Some(allocation.id),
    })
    .await
}

fn identity(extra: Value) -> Value {
    let mut body = json!({
        "uuid": UUID,
        "version": panel_version::current(),
        "protocol_version": PROTOCOL_VERSION,
    });
    if let (Some(body), Value::Object(extra)) = (body.as_object_mut(), extra) {
        body.extend(extra);
    }
    body
}

fn upload_url(server: &Server, backup: &Backup) -> String {
    format!("/api/daemon/servers/{}/backups/{}/upload", server.id, backup.uuid)
}

#[laravel::test]
async fn admins_configure_s3_backup_storage(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    app.get("/admin/settings")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("backups.driver", "local")
        .equals("backups.s3.has_secret_key", false);

    app.patch("/admin/settings/backups")
        .acting_as(&admin)
        .from("/admin/settings")
        .form([
            ("driver", "s3"),
            ("endpoint", "https://s3.example.com"),
            ("bucket", "backups"),
        ])
        .await
        .assert_redirect_back_with_errors(&["access_key"]);
    app.patch("/admin/settings/backups")
        .acting_as(&admin)
        .from("/admin/settings")
        .form([
            ("driver", "s3"),
            ("endpoint", "https://s3.example.com"),
            ("bucket", "backups"),
            ("access_key", "AKIDEXAMPLE"),
        ])
        .await
        .assert_redirect_back_with_errors(&["secret_key"]);

    app.patch("/admin/settings/backups")
        .acting_as(&admin)
        .from("/admin/settings")
        .form([
            ("driver", "s3"),
            ("endpoint", "https://s3.example.com"),
            ("region", "eu-central-1"),
            ("bucket", "backups"),
            ("access_key", "AKIDEXAMPLE"),
            ("secret_key", "very-secret"),
        ])
        .await
        .assert_session_has("success", "Backup settings updated.");

    // The secret is kept when the form leaves it empty, and never sent back to the browser.
    app.patch("/admin/settings/backups")
        .acting_as(&admin)
        .from("/admin/settings")
        .form([
            ("driver", "s3"),
            ("endpoint", "https://s3.example.com"),
            ("region", "eu-central-1"),
            ("bucket", "renamed"),
            ("access_key", "AKIDEXAMPLE"),
            ("secret_key", ""),
        ])
        .await
        .assert_session_has("success", "Backup settings updated.");
    let settings = app_settings::current().await?;
    let config = settings.s3_config().expect("S3 is configured");
    assert_eq!(config.bucket, "renamed");
    assert_eq!(config.secret_key, "very-secret");

    let response = app.get("/admin/settings").acting_as(&admin).await;
    response
        .assert_inertia()
        .equals("backups.driver", "s3")
        .equals("backups.s3.region", "eu-central-1")
        .equals("backups.s3.has_secret_key", true);
    assert!(!response.text().contains("very-secret"));

    Ok(())
}

#[laravel::test]
async fn nodes_get_presigned_part_urls_for_s3_backups(app: Application) -> laravel::Result<()> {
    let s3 = FakeS3::start(
        "<InitiateMultipartUploadResult><Bucket>backups</Bucket><UploadId>upload-1</UploadId></InitiateMultipartUploadResult>",
    );
    use_s3(&s3.endpoint()).await?;
    let server = s3_server().await?;
    let backup = create!(Backup::factory() {
        server: &server,
        status: "creating",
        disk: "s3",
    })
    .await?;

    let response = app
        .post(upload_url(&server, &backup))
        .token(SECRET)
        .json(identity(json!({ "size": 250 * 1024 * 1024 })))
        .await;
    response.assert_ok();
    let plan = response.json();
    assert_eq!(plan["part_size"], 100 * 1024 * 1024);
    let parts = plan["parts"].as_array().expect("a list of parts");
    assert_eq!(parts.len(), 3);
    let key = format!("/backups/panel/servers/{}/{}.tar.gz", server.id, backup.uuid);
    for (index, part) in parts.iter().enumerate() {
        let part = part.as_str().unwrap();
        assert!(part.starts_with(&format!("{}{key}?", s3.endpoint())), "{part}");
        assert!(part.contains(&format!("partNumber={}", index + 1)), "{part}");
        assert!(
            part.contains("uploadId=upload-1") && part.contains("X-Amz-Signature="),
            "{part}"
        );
    }
    assert!(plan["complete_url"].as_str().unwrap().contains("uploadId=upload-1"));
    assert!(plan["abort_url"].as_str().unwrap().contains("uploadId=upload-1"));
    assert_eq!(s3.requests(), vec![format!("POST {key}?uploads= HTTP/1.1")]);
    assert_eq!(
        Backup::find_or_fail(backup.id).await?.upload_id.as_deref(),
        Some("upload-1")
    );

    // Once the node reports the backup done, the upload ID is no longer needed.
    app.post(format!("/api/daemon/servers/{}/runtime", server.id))
        .token(SECRET)
        .json(identity(json!({
            "backup_id": backup.id,
            "backup_status": "completed",
            "backup_size_bytes": 250 * 1024 * 1024,
        })))
        .await
        .assert_successful();
    let finished = Backup::find_or_fail(backup.id).await?;
    assert_eq!(finished.status, "completed");
    assert_eq!(finished.upload_id, None);

    Ok(())
}

#[laravel::test]
async fn upload_plans_are_only_for_s3_backups_being_made(app: Application) -> laravel::Result<()> {
    let s3 = FakeS3::start("<UploadId>unused</UploadId>");
    use_s3(&s3.endpoint()).await?;
    let server = s3_server().await?;
    let local = create!(Backup::factory() {
        server: &server,
        status: "creating",
        disk: "local",
    })
    .await?;
    let done = create!(Backup::factory() {
        server: &server,
        status: "completed",
        disk: "s3",
    })
    .await?;
    let body = identity(json!({ "size": 1024 }));

    app.post(upload_url(&server, &local))
        .token(SECRET)
        .json(body.clone())
        .await
        .assert_status(409);
    app.post(upload_url(&server, &done))
        .token(SECRET)
        .json(body.clone())
        .await
        .assert_status(409);
    app.post(upload_url(&server, &done))
        .token("wrong-secret")
        .json(body.clone())
        .await
        .assert_unauthorized();
    app.post(upload_url(&server, &done))
        .token(SECRET)
        .json(json!({ "size": 1024 }))
        .await
        .assert_unprocessable();
    assert!(s3.requests().is_empty());

    Ok(())
}
