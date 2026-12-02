use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_table("allocations").await? || tx.schema().has_column("allocations", "server_id").await? {
        return Ok(());
    }

    tx.schema()
        .alter("allocations", |table| {
            table.foreign_id("server_id").nullable().constrained().null_on_delete();
        })
        .await
}
