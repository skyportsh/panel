//! Mirrors `0001_01_01_000001_create_cache_table.php`: the PHP cache tables, whose `expiration`
//! is a Unix timestamp (the framework's own `cache::tables!()` uses a timestamp column).
use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("cache", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.string("key").primary();
            table.medium_text("value");
            table.integer("expiration").index();
        })
        .await?;

    tx.schema()
        .create("cache_locks", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.string("key").primary();
            table.string("owner");
            table.integer("expiration").index();
        })
        .await
}
