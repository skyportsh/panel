use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("passkeys", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.string("name");
            table.string("credential_id").unique();
            table.long_text("public_key");
            table.string("aaguid").nullable();
            table.json("transports").nullable();
            table.big_integer("counter").unsigned().default("0");
            table.timestamp("last_used_at").nullable();
            table.timestamps();
        })
        .await
}
