use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_table("server_users").await? {
        return Ok(());
    }

    tx.schema()
        .create("server_users", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.foreign_id("server_id").constrained().cascade_on_delete();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.json("permissions");
            table.timestamps();

            table.unique(["server_id", "user_id"]);
        })
        .await
}
