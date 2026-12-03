//! PHP's SQLite installs load `database/schema/sqlite-schema.sql`, which was dumped before the
//! migrations were squashed and differs from what they build on MySQL/MariaDB and PostgreSQL. On
//! SQLite, `status` gets the dump's `CHECK` constraint, so a database migrated from scratch matches
//! one built from the dump (`tests/schema_test.rs`).
use laravel::db::{AnyTransaction, Driver};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_table("backups").await? {
        return Ok(());
    }

    let sqlite = tx.driver() == Driver::Sqlite;
    tx.schema()
        .create("backups", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.foreign_id("server_id").constrained().cascade_on_delete();
            table.string("name");
            table.uuid("uuid").unique();
            table.big_integer("size_bytes").unsigned().default("0");
            table.string("checksum").nullable();
            if sqlite {
                table
                    .enumeration("status", ["creating", "completed", "failed", "restoring"])
                    .default("creating");
            } else {
                table.string("status").default("creating");
            }
            table.text("error").nullable();
            table.timestamp("completed_at").nullable();
            table.timestamps();

            table.index(["server_id", "status"]);
        })
        .await
}
