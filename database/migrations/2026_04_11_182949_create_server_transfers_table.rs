//! PHP's SQLite installs load `database/schema/sqlite-schema.sql`, which was dumped before the
//! migrations were squashed and differs from what they build on MySQL/MariaDB and PostgreSQL. On
//! SQLite this builds the dump's table, so a database migrated from scratch matches one built from
//! the dump (`tests/schema_test.rs`): `archive_size_bytes` and `progress` are `NOT NULL DEFAULT 0`,
//! `status` has a `CHECK` constraint, and there is no `(server_id, status)` index.
use laravel::db::{AnyTransaction, Driver};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_table("server_transfers").await? {
        return Ok(());
    }

    let sqlite = tx.driver() == Driver::Sqlite;
    tx.schema()
        .create("server_transfers", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.foreign_id("server_id").constrained().cascade_on_delete();
            table.foreign_id("source_node_id").references("nodes").cascade_on_delete();
            table.foreign_id("target_node_id").references("nodes").cascade_on_delete();
            table.foreign_id("target_allocation_id").references("allocations").cascade_on_delete();
            if sqlite {
                table.big_integer("archive_size_bytes").unsigned().default("0");
                table.integer("progress").unsigned().default("0");
                table
                    .enumeration(
                        "status",
                        [
                            "archiving",
                            "transferring",
                            "extracting",
                            "completing",
                            "completed",
                            "failed",
                            "cancelled",
                        ],
                    )
                    .default("archiving");
            } else {
                table.big_integer("archive_size_bytes").unsigned().nullable();
                table.integer("progress").unsigned().nullable();
                table.string("status").default("archiving");
            }
            table.text("error").nullable();
            table.timestamps();

            if !sqlite {
                table.index(["server_id", "status"]);
            }
        })
        .await
}
