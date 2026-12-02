use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_table("firewall_rules").await? {
        return Ok(());
    }

    tx.schema()
        .create("firewall_rules", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.foreign_id("server_id").constrained().cascade_on_delete();
            table.string("direction");
            table.string("action");
            table.string("protocol");
            table.string("source").default("0.0.0.0/0");
            table.integer("port_start").unsigned().nullable();
            table.integer("port_end").unsigned().nullable();
            table.string("notes").nullable();
            table.timestamps();

            table.index(["server_id", "direction"]);
        })
        .await
}
