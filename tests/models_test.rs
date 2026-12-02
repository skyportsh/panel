//! Models read and write the PHP panel's rows, including values PHP encrypted.

use app::models::{
    Allocation, ApiKey, AppSetting, Backup, Cargo, DatabaseHost, FirewallRule, Interconnect, Location, Node,
    NodeCredential, Passkey, Server, ServerDatabase, ServerTransfer, ServerUser, User, UserActivity, Workflow,
};
use app::support::php_crypt;
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;

// Encrypted by PHP with `app::testing::TEST_APP_KEY`.
const PHP_ENCRYPT_STRING: &str = "eyJpdiI6IkxCeE5JZ2kvZ2Z6VmZJRldDY3ExMEE9PSIsInZhbHVlIjoiV2tKVFhRRDRaa2N6bGhKbFJhZlVaQT09IiwibWFjIjoiNzQ5MDM2MWY0YzM0MmJkNjk5NmRhNGViMmE4ZTMwOWNiYmNkNWUzOGIzMGI4M2Q3ZTU5Y2ExMTBkMjk4Zjk3NCIsInRhZyI6IiJ9";
const PHP_ENCRYPT_SERIALIZED: &str = "eyJpdiI6Ind5YXQxV21SN082QkdjZWcvSGRYS3c9PSIsInZhbHVlIjoibi9Ka2RTVnRzS0NCWThta3hJa2U5dlNsWTBkejVUVFBhNWZjOWZ3WFNubz0iLCJtYWMiOiJkZWM2MzUwNjM3MTM3NjlhMTY1M2Y1ZTI5OWYyZWQ0NmIzYzFmMDNhYjQwNjNlOGY4MTMzY2I5NTNmYzA0Yjc3IiwidGFnIjoiIn0=";
const PHP_RECOVERY_CODES: &str = "eyJpdiI6Ik1PN0xxQWNQWW9RUUhlSXRjSEpFU1E9PSIsInZhbHVlIjoiNkxLTGx5OURiQmtseHRNVmhSd0RzVEhSSXQrdlAwV0V5L2RTL013RFJwaz0iLCJtYWMiOiI1NzZkYzhiOTI3NmQ2MDEzOGQ1NzgyZmY1M2MzY2U4NzcwZjc1MWY0YmIwMTFhOTg1MGFjZmNiZDI4ZDdkYzEyIiwidGFnIjoiIn0=";

#[laravel::test]
async fn every_factory_creates_a_row(_app: Application) -> laravel::Result<()> {
    User::factory().create().await?;
    UserActivity::factory().create().await?;
    Passkey::factory().create().await?;
    Location::factory().create().await?;
    Node::factory().create().await?;
    NodeCredential::factory().create().await?;
    Cargo::factory().create().await?;
    AppSetting::factory().create().await?;
    Server::factory().create().await?;
    Allocation::factory().create().await?;
    FirewallRule::factory().create().await?;
    Interconnect::factory().create().await?;
    ServerUser::factory().create().await?;
    Backup::factory().create().await?;
    Workflow::factory().create().await?;
    ServerTransfer::factory().create().await?;
    DatabaseHost::factory().create().await?;
    ServerDatabase::factory().create().await?;
    ApiKey::factory().create().await?;

    Ok(())
}

#[laravel::test]
async fn relationships_load(_app: Application) -> laravel::Result<()> {
    let server = Server::factory().create().await?;
    let loaded = Server::query()
        .with((Server::user, Server::node, Server::cargo))
        .find_or_fail(server.id)
        .await?;

    assert_eq!(loaded.user.id, server.user_id);
    assert_eq!(loaded.node.id, server.node_id);

    Ok(())
}

#[laravel::test]
async fn reads_values_php_encrypted_with_encrypt_string(_app: Application) -> laravel::Result<()> {
    let host = DatabaseHost::factory().create().await?;
    let id = host.id;
    db::query!("UPDATE database_hosts SET password = {PHP_ENCRYPT_STRING} WHERE id = {id}")
        .update()
        .await?;

    let host = DatabaseHost::find_or_fail(id).await?;

    assert_eq!(host.password.as_str(), "db-secret");

    Ok(())
}

#[laravel::test]
async fn writes_values_php_can_decrypt(_app: Application) -> laravel::Result<()> {
    let host = create!(DatabaseHost::factory() { password: "written-by-rust" }).await?;
    let id = host.id;

    let stored: String = db::query!("SELECT password FROM database_hosts WHERE id = {id}")
        .scalar::<String>()
        .await?
        .expect("the row exists");

    assert_ne!(stored, "written-by-rust");
    assert_eq!(laravel::crypt::decrypt_string(&stored)?, "written-by-rust");

    Ok(())
}

#[laravel::test]
fn decrypts_fortify_two_factor_values(_app: Application) -> laravel::Result<()> {
    assert_eq!(
        php_crypt::decrypt_serialized_string(PHP_ENCRYPT_SERIALIZED)?,
        "JBSWY3DPEHPK3PXP"
    );
    assert_eq!(
        php_crypt::decrypt_serialized_string(PHP_RECOVERY_CODES)?,
        r#"["abc-def","ghi-jkl"]"#
    );
    assert!(php_crypt::decrypt_serialized_string(PHP_ENCRYPT_STRING).is_err());

    let payload = php_crypt::encrypt_serialized_string("round trip")?;
    assert_eq!(php_crypt::decrypt_serialized_string(&payload)?, "round trip");

    Ok(())
}

#[laravel::test]
async fn secrets_stay_out_of_json(_app: Application) -> laravel::Result<()> {
    let user = User::factory().with_two_factor().create().await?;
    let json = serde_json::to_value(&user)?;

    for hidden in [
        "password",
        "remember_token",
        "two_factor_secret",
        "two_factor_recovery_codes",
    ] {
        assert!(json.get(hidden).is_none(), "{hidden} is serialized");
    }
    assert!(json.get("email").is_some());

    let key = ApiKey::factory().create().await?;
    assert!(serde_json::to_value(&key)?.get("token_hash").is_none());

    Ok(())
}
