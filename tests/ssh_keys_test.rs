//! SSH keys: users add public keys on the security page, and skyportd's SFTP server logs them in
//! with those keys through `POST /api/daemon/sftp/auth`.

use app::models::{Allocation, Node, NodeCredential, Server, User, UserSshKey};
use app::services::ssh_keys;
use app::support::hashing::sha256_hex;
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

const ED25519: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGtxbAxQGkzZ+H4IhH2GAPOb6WOZ2C8yyESwDiZFCCrA alice@laptop";
const OTHER_ED25519: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIO+g0RDLiKRFhkGtEcAGsK2JNsgo0czIErHMloeIfmzy";
const SFTP_SECRET: &str = "sftp-daemon-secret";

fn confirmed() -> Value {
    json!({ "auth": { "password_confirmed_at": laravel::now().timestamp().as_second() } })
}

async fn stored_keys(user: &User) -> laravel::Result<Vec<UserSshKey>> {
    UserSshKey::query().filter(UserSshKey::user_id.eq(user.id)).get().await
}

#[laravel::test]
async fn users_add_and_remove_ssh_keys(app: Application) -> laravel::Result<()> {
    let user = create!(User::factory() { email: "alice@example.com" }).await?;

    app.post("/settings/ssh-keys")
        .acting_as(&user)
        .with_session(confirmed())
        .from("/settings/security")
        .form([("name", "Laptop"), ("public_key", ED25519)])
        .await
        .assert_redirect_to("/settings/security")
        .assert_session_has("success", "SSH key added.");
    let keys = stored_keys(&user).await?;
    assert_eq!(keys.len(), 1);
    let parsed = ssh_keys::parse(ED25519).unwrap();
    assert_eq!(keys[0].fingerprint, parsed.fingerprint);
    assert_eq!(keys[0].public_key, parsed.openssh);

    app.get("/settings/security")
        .acting_as(&user)
        .await
        .assert_inertia()
        .has_count("sshKeys", 1)
        .equals("sshKeys.0.name", "Laptop")
        .equals("sshKeys.0.algorithm", "ssh-ed25519")
        .equals("sshKeys.0.fingerprint", parsed.fingerprint.as_str());

    app.post("/settings/ssh-keys")
        .acting_as(&user)
        .with_session(confirmed())
        .from("/settings/security")
        .form([("name", "Again"), ("public_key", ED25519)])
        .await
        .assert_redirect_back_with_errors(&["public_key"]);
    app.post("/settings/ssh-keys")
        .acting_as(&user)
        .with_session(confirmed())
        .from("/settings/security")
        .form([
            ("name", "Private"),
            ("public_key", "-----BEGIN OPENSSH PRIVATE KEY-----"),
        ])
        .await
        .assert_redirect_back_with_errors(&["public_key"]);
    assert_eq!(stored_keys(&user).await?.len(), 1);

    let other = User::factory().create().await?;
    app.delete(format!("/settings/ssh-keys/{}", keys[0].id))
        .acting_as(&other)
        .with_session(confirmed())
        .await
        .assert_not_found();
    app.delete(format!("/settings/ssh-keys/{}", keys[0].id))
        .acting_as(&user)
        .with_session(confirmed())
        .from("/settings/security")
        .await
        .assert_session_has("success", "SSH key removed.");
    assert!(stored_keys(&user).await?.is_empty());

    Ok(())
}

#[laravel::test]
async fn adding_ssh_keys_needs_a_recent_password_confirmation(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.post("/settings/ssh-keys")
        .acting_as(&user)
        .json(json!({ "name": "Laptop", "public_key": ED25519 }))
        .await
        .assert_status(423);
    assert!(stored_keys(&user).await?.is_empty());

    Ok(())
}

struct Setup {
    server: Server,
    user: User,
}

async fn sftp_setup() -> laravel::Result<Setup> {
    let node = create!(Node::factory() { daemon_uuid: None::<String> }).await?;
    create!(NodeCredential::factory() {
        node: &node,
        daemon_secret_hash: Some(sha256_hex(SFTP_SECRET.as_bytes())),
    })
    .await?;
    let user = create!(User::factory() { email: "player@example.com" }).await?;
    let allocation = create!(Allocation::factory() { node: &node }).await?;
    let server = create!(Server::factory() {
        node: &node,
        user: &user,
        allocation_id: Some(allocation.id),
    })
    .await?;
    Ok(Setup { server, user })
}

fn key_login(app: &Application, username: &str, key: &str) -> laravel::testing::TestRequest {
    app.post("/api/daemon/sftp/auth")
        .json(json!({ "username": username, "type": "public_key", "public_key": key }))
        .token(SFTP_SECRET)
}

#[laravel::test]
async fn sftp_logs_users_in_with_their_ssh_keys(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;
    let parsed = ssh_keys::parse(ED25519).unwrap();
    create!(UserSshKey {
        user_id: setup.user.id,
        name: "Laptop",
        fingerprint: parsed.fingerprint,
        public_key: parsed.openssh.clone(),
    })
    .await?;
    let username = format!("player@example.com.{}", setup.server.id);

    key_login(&app, &username, &parsed.openssh)
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "server_id": setup.server.id,
            "user_id": setup.user.id,
            "permissions": ["*"],
        }));

    key_login(&app, &username, OTHER_ED25519).await.assert_forbidden();
    key_login(&app, &username, "not a key").await.assert_forbidden();

    // Someone else's key doesn't open this account.
    let mallory = create!(User::factory() { email: "mallory@example.com" }).await?;
    let other = ssh_keys::parse(OTHER_ED25519).unwrap();
    create!(UserSshKey {
        user_id: mallory.id,
        name: "Mallory",
        fingerprint: other.fingerprint,
        public_key: other.openssh,
    })
    .await?;
    key_login(&app, &username, OTHER_ED25519).await.assert_forbidden();

    Ok(())
}
