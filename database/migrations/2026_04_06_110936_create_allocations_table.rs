use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("allocations", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.foreign_id("node_id").constrained().cascade_on_delete();
            table.string("bind_ip").default("0.0.0.0");
            table.integer("port").unsigned();
            table.string("ip_alias").nullable();
            table.timestamps();

            table.unique(["node_id", "bind_ip", "port"]);
        })
        .await
}
