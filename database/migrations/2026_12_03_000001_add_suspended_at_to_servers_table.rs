use laravel::db::AnyTransaction;

/// When an admin suspended the server: its users lose access until it's unsuspended.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_column("servers", "suspended_at").await? {
        return Ok(());
    }

    tx.schema()
        .alter("servers", |table| {
            table.timestamp("suspended_at").nullable();
        })
        .await
}
