use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_table("workflows").await? {
        return Ok(());
    }

    tx.schema()
        .create("workflows", |table| {
            table.id();
            table.foreign_id("server_id").constrained().cascade_on_delete();
            table.string("name");
            table.boolean("enabled").default(true);
            table.json("nodes");
            table.json("edges");
            table.timestamps();
        })
        .await
}
