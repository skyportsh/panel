use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("database_hosts", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.string("name");
            table.string("host").length(253);
            table.integer("port").unsigned().default("3306");
            table.string("username");
            table.text("password");
            table.integer("max_databases").unsigned().nullable();
            table.foreign_id("node_id").nullable().constrained().null_on_delete();
            table.timestamps();
        })
        .await
}
