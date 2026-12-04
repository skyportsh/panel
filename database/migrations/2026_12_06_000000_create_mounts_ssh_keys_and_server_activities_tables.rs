use laravel::db::AnyTransaction;

/// Wings parity, batch 3: mounts admins attach to servers, SSH keys for SFTP logins, the per-server
/// activity log, CPU pinning and block IO weight for servers, and S3 storage for backups.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_table("mounts").await? {
        tx.schema()
            .create("mounts", |table| {
                table.charset("utf8mb4");
                table.collation("utf8mb4_unicode_ci");
                table.id();
                table.string("name").unique();
                table.text("description").nullable();
                table.string("source");
                table.string("target");
                table.boolean("read_only").default("0");
                table.timestamps();
            })
            .await?;
    }

    if !tx.schema().has_table("mount_server").await? {
        tx.schema()
            .create("mount_server", |table| {
                table.charset("utf8mb4");
                table.collation("utf8mb4_unicode_ci");
                table.id();
                table.foreign_id("mount_id").constrained().cascade_on_delete();
                table.foreign_id("server_id").constrained().cascade_on_delete();
                table.timestamps();

                table.unique(["mount_id", "server_id"]);
            })
            .await?;
    }

    if !tx.schema().has_table("user_ssh_keys").await? {
        tx.schema()
            .create("user_ssh_keys", |table| {
                table.charset("utf8mb4");
                table.collation("utf8mb4_unicode_ci");
                table.id();
                table.foreign_id("user_id").constrained().cascade_on_delete();
                table.string("name");
                table.string("fingerprint");
                table.text("public_key");
                table.timestamps();

                table.unique(["user_id", "fingerprint"]);
            })
            .await?;
    }

    if !tx.schema().has_table("server_activities").await? {
        tx.schema()
            .create("server_activities", |table| {
                table.charset("utf8mb4");
                table.collation("utf8mb4_unicode_ci");
                table.id();
                table.foreign_id("server_id").constrained().cascade_on_delete();
                table.foreign_id("user_id").nullable().constrained().null_on_delete();
                table.string("event");
                table.string("ip").nullable();
                table.json("properties").nullable();
                table.timestamps();

                table.index(["server_id", "created_at"]);
            })
            .await?;
    }

    if !tx.schema().has_column("servers", "cpu_pinning").await? {
        tx.schema()
            .alter("servers", |table| {
                table.string("cpu_pinning").nullable();
                table.integer("io_weight").unsigned().default("500");
            })
            .await?;
    }

    if tx.schema().has_column("backups", "disk").await? {
        return Ok(());
    }

    tx.schema()
        .alter("backups", |table| {
            table.string("disk").default("local");
            table.string("upload_id").nullable();
        })
        .await
}
