use laravel::db::AnyTransaction;

/// Node resource limits (0 = unlimited) with an overallocation percentage, maintenance mode and a
/// description, as Pterodactyl nodes have.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    for column in [
        "description",
        "memory_mib",
        "memory_overallocate",
        "disk_mib",
        "disk_overallocate",
        "maintenance_mode",
    ] {
        if tx.schema().has_column("nodes", column).await? {
            continue;
        }
        tx.schema()
            .alter("nodes", |table| match column {
                "description" => {
                    table.text(column).nullable();
                }
                "maintenance_mode" => {
                    table.boolean(column).default("0");
                }
                _ => {
                    table.integer(column).unsigned().default("0");
                }
            })
            .await?;
    }

    Ok(())
}
