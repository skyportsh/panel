use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("servers", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("node_id").constrained().cascade_on_delete();
            table.foreign_id("cargo_id").constrained().cascade_on_delete();
            table.string("name");
            table.integer("memory_mib").unsigned();
            table.integer("cpu_limit").unsigned().default(0);
            table.integer("disk_mib").unsigned();
            table.string("status").default("pending");
            table.timestamps();

            table.index("name");
            table.index("status");
        })
        .await
}
