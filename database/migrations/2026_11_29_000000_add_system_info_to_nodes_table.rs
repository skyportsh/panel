use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_column("nodes", "system_info").await? {
        return Ok(());
    }

    tx.schema()
        .alter("nodes", |table| {
            table.json("system_info").nullable().after("daemon_version");
        })
        .await
}
