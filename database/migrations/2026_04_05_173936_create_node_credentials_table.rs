use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("node_credentials", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.foreign_id("node_id").unique().constrained().cascade_on_delete();
            table.string("enrollment_token_hash").length(64).nullable().unique();
            table.timestamp("enrollment_expires_at").nullable();
            table.timestamp("enrollment_used_at").nullable();
            table.string("daemon_secret_hash").length(64).nullable().unique();
            table.timestamp("daemon_secret_issued_at").nullable();
            table.timestamps();
        })
        .await
}
