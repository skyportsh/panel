use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_column("servers", "database_limit").await? {
        return Ok(());
    }

    tx.schema()
        .alter("servers", |table| {
            table.integer("database_limit").unsigned().default("0").after("allocation_limit");
        })
        .await
}
