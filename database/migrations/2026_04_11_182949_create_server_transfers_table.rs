use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_table("server_transfers").await? {
        return Ok(());
    }

    tx.schema()
        .create("server_transfers", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.foreign_id("server_id").constrained().cascade_on_delete();
            table.foreign_id("source_node_id").references("nodes").cascade_on_delete();
            table.foreign_id("target_node_id").references("nodes").cascade_on_delete();
            table.foreign_id("target_allocation_id").references("allocations").cascade_on_delete();
            table.big_integer("archive_size_bytes").unsigned().nullable();
            table.integer("progress").unsigned().nullable();
            table.string("status").default("archiving");
            table.text("error").nullable();
            table.timestamps();

            table.index(["server_id", "status"]);
        })
        .await
}
