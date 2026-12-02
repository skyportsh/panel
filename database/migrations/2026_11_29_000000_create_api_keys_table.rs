use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("api_keys", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.string("type").length(20);
            table.string("identifier").length(16).unique();
            table.string("token_hash").length(64).unique();
            table.string("name").length(120);
            table.json("permissions");
            table.json("allowed_ips").nullable();
            table.json("allowed_servers").nullable();
            table.small_integer("rate_limit").unsigned().nullable();
            table.timestamp("expires_at").nullable();
            table.timestamp("last_used_at").nullable();
            table.string("last_used_ip").length(45).nullable();
            table.timestamp("revoked_at").nullable();
            table.timestamps();

            table.index(["user_id", "type", "created_at"]);
            table.index("expires_at");
            table.index("revoked_at");
        })
        .await
}
