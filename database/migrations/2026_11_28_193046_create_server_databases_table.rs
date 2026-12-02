use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("server_databases", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.foreign_id("server_id").constrained().cascade_on_delete();
            table.foreign_id("database_host_id").references("database_hosts").restrict_on_delete();
            table.string("name").length(48);
            table.string("database").length(64);
            table.string("username").length(32);
            table.string("remote").default("%");
            table.text("password");
            table.timestamps();

            table.unique(["database_host_id", "database"]);
            table.unique(["database_host_id", "username"]);
            table.index("server_id");
        })
        .await
}
