use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_table("interconnects").await? {
        return Ok(());
    }

    tx.schema()
        .create("interconnects", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("node_id").constrained().cascade_on_delete();
            table.string("name");
            table.timestamps();

            table.unique(["user_id", "node_id", "name"]);
        })
        .await
}
