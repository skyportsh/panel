use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("nodes", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.foreign_id("location_id").constrained().cascade_on_delete();
            table.string("name").unique();
            table.string("fqdn").unique();
            table.integer("daemon_port").unsigned().default("2800");
            table.integer("sftp_port").unsigned().default("3128");
            table.boolean("use_ssl").default("0");
            table.timestamps();
        })
        .await
}
