use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("app_settings", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.string("key").unique();
            table.text("value").nullable();
            table.timestamps();
        })
        .await
}
