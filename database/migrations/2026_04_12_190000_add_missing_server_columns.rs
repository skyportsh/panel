use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let columns = [
        "allocation_id",
        "docker_image",
        "startup_command_override",
        "docker_image_override",
        "backup_limit",
        "allocation_limit",
        "last_error",
    ];
    for column in columns {
        if tx.schema().has_column("servers", column).await? {
            continue;
        }
        tx.schema()
            .alter("servers", |table| match column {
                "allocation_id" => {
                    table
                        .foreign_id("allocation_id")
                        .nullable()
                        .after("cargo_id")
                        .constrained()
                        .null_on_delete();
                }
                "docker_image" => {
                    table.string(column).nullable().after("name");
                }
                "startup_command_override" => {
                    table.string(column).nullable().after("docker_image");
                }
                "docker_image_override" => {
                    table.string(column).nullable().after("startup_command_override");
                }
                "backup_limit" => {
                    table.integer(column).unsigned().default("0").after("disk_mib");
                }
                "allocation_limit" => {
                    table.integer(column).unsigned().default("0").after("backup_limit");
                }
                _ => {
                    table.text(column).nullable().after("status");
                }
            })
            .await?;
    }

    Ok(())
}
