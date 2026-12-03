use laravel::db::{AnyTransaction, Driver};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_column("node_credentials", "daemon_callback_token").await? {
        tx.schema()
            .alter("node_credentials", |table| {
                table.text("daemon_callback_token").nullable().after("daemon_secret_issued_at");
            })
            .await?;
    }

    let node_columns = [
        ("status", "use_ssl"),
        ("enrolled_at", "status"),
        ("last_seen_at", "enrolled_at"),
        ("daemon_uuid", "last_seen_at"),
        ("daemon_version", "daemon_uuid"),
    ];
    for (column, after) in node_columns {
        if tx.schema().has_column("nodes", column).await? {
            continue;
        }
        tx.schema()
            .alter("nodes", |table| match column {
                "status" => {
                    table.string("status").default("draft").after(after);
                }
                "enrolled_at" | "last_seen_at" => {
                    table.timestamp(column).nullable().after(after);
                }
                _ => {
                    table.string(column).nullable().after(after);
                }
            })
            .await?;
    }

    // PHP's SQLite installs load `database/schema/sqlite-schema.sql`, which has a unique index on
    // `daemon_uuid` that the PHP migrations don't create on MySQL/MariaDB and PostgreSQL. A SQLite
    // database migrated from scratch gets it too, so it matches one built from the dump.
    if tx.driver() == Driver::Sqlite && !tx.schema().has_index("nodes", "nodes_daemon_uuid_unique").await? {
        tx.schema()
            .alter("nodes", |table| {
                table.unique("daemon_uuid");
            })
            .await?;
    }

    if !tx.schema().has_column("users", "is_admin").await? {
        tx.schema()
            .alter("users", |table| {
                table.boolean("is_admin").default("0").after("password");
            })
            .await?;
    }
    if !tx.schema().has_column("users", "suspended_at").await? {
        tx.schema()
            .alter("users", |table| {
                table.timestamp("suspended_at").nullable().after("is_admin");
            })
            .await?;
    }

    Ok(())
}
