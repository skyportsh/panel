use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("user_activities", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.string("action");
            table.string("route_name").nullable();
            table.string("method").length(10);
            table.string("path");
            table.small_integer("status_code").unsigned().nullable();
            table.text("user_agent").nullable();
            table.json("context").nullable();
            table.timestamps();

            table.index(["user_id", "created_at"]);
        })
        .await
}
