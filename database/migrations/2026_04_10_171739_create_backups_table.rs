use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_table("backups").await? {
        return Ok(());
    }

    tx.schema()
        .create("backups", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.foreign_id("server_id").constrained().cascade_on_delete();
            table.string("name");
            table.uuid("uuid").unique();
            table.big_integer("size_bytes").unsigned().default("0");
            table.string("checksum").nullable();
            table.string("status").default("creating");
            table.text("error").nullable();
            table.timestamp("completed_at").nullable();
            table.timestamps();

            table.index(["server_id", "status"]);
        })
        .await
}
