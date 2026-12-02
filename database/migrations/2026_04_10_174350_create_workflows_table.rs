use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_table("workflows").await? {
        return Ok(());
    }

    tx.schema()
        .create("workflows", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.foreign_id("server_id").constrained().cascade_on_delete();
            table.string("name");
            table.boolean("enabled").default("1");
            table.json("nodes");
            table.json("edges");
            table.timestamps();
        })
        .await
}
