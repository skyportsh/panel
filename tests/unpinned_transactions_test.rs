//! Requests whose services run transactions, on a database connected the way production connects
//! (`app::testing::configure_unpinned`): a pool of connections with no test transaction pinning
//! them together, the database session and cache stores, and a short SQLite busy timeout. A query
//! that runs beside an open transaction instead of through it waits for the transaction's write
//! lock here and fails with production's "database is locked" error.

use app::models::{Node, NodeCredential};
use app::testing::admin;
use laravel::testing::prelude::*;
use serde_json::json;

fn production_like() -> Application {
    app::testing::configure_unpinned()
        .with_envs([("SESSION_DRIVER", "database"), ("CACHE_STORE", "database")])
        .create()
}

/// The mode itself: a write beside a transaction that has written fails instead of joining it.
#[laravel::test(app = production_like)]
async fn a_write_beside_an_open_transaction_waits_for_it() -> laravel::Result<()> {
    let node = Node::factory().create().await?;
    let node_id = node.id;

    let mut tx = laravel::db::begin().await?;
    tx.query("update nodes set name = 'inside' where id = ?")
        .bind(node_id)
        .update()
        .await?;
    let beside = laravel::db::query!("update nodes set fqdn = 'beside.example.com' where id = {node_id}")
        .update()
        .await;
    tx.rollback().await?;

    let error = beside.expect_err("a write beside the transaction should wait for it and fail");
    assert!(format!("{error:#}").contains("locked"), "{error:#}");

    Ok(())
}

#[laravel::test(app = production_like)]
async fn configure_token_issues_a_token_on_an_unpinned_database(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let node = Node::factory().create().await?;

    for _ in 0..2 {
        app.post(format!("/admin/nodes/{}/configure-token", node.id))
            .acting_as(&admin)
            .json(json!({}))
            .await
            .assert_ok()
            .assert_json_path("status", "configured");
    }

    assert_eq!(Node::find_or_fail(node.id).await?.status, "configured");
    assert!(
        NodeCredential::query()
            .filter(NodeCredential::node_id.eq(node.id))
            .first()
            .await?
            .is_some_and(|credential| credential.enrollment_token_hash.is_some())
    );

    Ok(())
}

/// Production SQLite connections run in WAL mode, so readers don't wait for a writer.
#[laravel::test(app = production_like)]
async fn sqlite_connections_use_write_ahead_logging() -> laravel::Result<()> {
    let modes = laravel::db::default_connection()?
        .query("PRAGMA journal_mode")
        .select_as::<String>()
        .await?;

    assert_eq!(modes, ["wal"]);
    Ok(())
}
