use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_table("interconnect_server").await? {
        return Ok(());
    }

    tx.schema()
        .create("interconnect_server", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.foreign_id("interconnect_id").constrained().cascade_on_delete();
            table.foreign_id("server_id").constrained().cascade_on_delete();
            table.timestamps();

            table.unique(["interconnect_id", "server_id"]);
        })
        .await
}
