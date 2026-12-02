//! Mirrors `0001_01_01_000000_create_users_table.php`.
use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("users", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.string("name");
            table.string("email").unique();
            table.timestamp("email_verified_at").nullable();
            table.string("password");
            table.remember_token();
            table.timestamps();
        })
        .await?;

    tx.schema()
        .create("password_reset_tokens", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.string("email").primary();
            table.string("token");
            table.timestamp("created_at").nullable();
        })
        .await?;

    // The PHP session table: `last_activity` is a Unix timestamp, read by `crate::session`.
    tx.schema()
        .create("sessions", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.string("id").primary();
            table.foreign_id("user_id").nullable().index();
            table.string("ip_address").length(45).nullable();
            table.text("user_agent").nullable();
            table.long_text("payload");
            table.integer("last_activity").index();
        })
        .await
}
