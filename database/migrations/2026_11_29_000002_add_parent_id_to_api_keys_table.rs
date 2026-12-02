use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_column("api_keys", "parent_id").await? {
        return Ok(());
    }

    tx.schema()
        .alter("api_keys", |table| {
            table.foreign_id("parent_id").nullable().after("user_id").references("api_keys").cascade_on_delete();
            table.index("parent_id");
        })
        .await
}
