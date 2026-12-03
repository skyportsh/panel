//! PHP's SQLite installs load `database/schema/sqlite-schema.sql`, which was dumped before the
//! migrations were squashed and differs from what they build on MySQL/MariaDB and PostgreSQL. On
//! SQLite, `direction`, `action` and `protocol` get the dump's `CHECK` constraints, so a database
//! migrated from scratch matches one built from the dump (`tests/schema_test.rs`).
use laravel::db::{AnyTransaction, Driver};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_table("firewall_rules").await? {
        return Ok(());
    }

    let sqlite = tx.driver() == Driver::Sqlite;
    tx.schema()
        .create("firewall_rules", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.foreign_id("server_id").constrained().cascade_on_delete();
            if sqlite {
                table.enumeration("direction", ["inbound", "outbound"]);
                table.enumeration("action", ["allow", "deny"]);
                table.enumeration("protocol", ["tcp", "udp", "icmp"]);
            } else {
                table.string("direction");
                table.string("action");
                table.string("protocol");
            }
            table.string("source").default("0.0.0.0/0");
            table.integer("port_start").unsigned().nullable();
            table.integer("port_end").unsigned().nullable();
            table.string("notes").nullable();
            table.timestamps();

            table.index(["server_id", "direction"]);
        })
        .await
}
