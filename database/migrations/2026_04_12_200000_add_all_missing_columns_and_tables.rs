use laravel::db::{AnyTransaction, Driver};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    // PHP's SQLite installs load `database/schema/sqlite-schema.sql`, where `config_stop` and
    // `install_container` are `text`; the PHP migrations make them `string` on MySQL/MariaDB and
    // PostgreSQL. A SQLite database migrated from scratch matches the dump.
    let long_string = if tx.driver() == Driver::Sqlite { "text" } else { "string" };
    // (column, kind, after)
    let cargo_columns = [
        ("features", "json", "description"),
        ("docker_images", "json", "features"),
        ("file_denylist", "json", "docker_images"),
        ("file_hidden_list", "json", "file_denylist"),
        ("startup_command", "text", "file_hidden_list"),
        ("config_files", "text", "startup_command"),
        ("config_startup", "text", "config_files"),
        ("config_logs", "text", "config_startup"),
        ("config_stop", long_string, "config_logs"),
        ("install_script", "long_text", "config_stop"),
        ("install_container", long_string, "install_script"),
        ("install_entrypoint", "string", "install_container"),
        ("variables", "json", "install_entrypoint"),
        ("requires_privileged", "boolean", "variables"),
    ];
    for (column, kind, after) in cargo_columns {
        if tx.schema().has_column("cargos", column).await? {
            continue;
        }
        tx.schema()
            .alter("cargos", |table| match kind {
                "json" => {
                    table.json(column).nullable().after(after);
                }
                "text" => {
                    table.text(column).nullable().after(after);
                }
                "long_text" => {
                    table.long_text(column).nullable().after(after);
                }
                "string" => {
                    table.string(column).nullable().after(after);
                }
                _ => {
                    table.boolean(column).default("0").after(after);
                }
            })
            .await?;
    }

    if !tx.schema().has_table("server_transfers").await? {
        tx.schema()
            .create("server_transfers", |table| {
                table.charset("utf8mb4");
                table.collation("utf8mb4_unicode_ci");
                table.id();
                table.foreign_id("server_id").constrained().cascade_on_delete();
                table.foreign_id("source_node_id").references("nodes").cascade_on_delete();
                table.foreign_id("target_node_id").references("nodes").cascade_on_delete();
                table.foreign_id("target_allocation_id").nullable().references("allocations").null_on_delete();
                table.big_integer("archive_size_bytes").unsigned().default("0");
                table.integer("progress").unsigned().default("0");
                table.string("status").default("archiving");
                table.text("error").nullable();
                table.timestamps();

                table.index(["server_id", "status"]);
            })
            .await?;
    }

    Ok(())
}
