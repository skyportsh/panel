use laravel::db::AnyTransaction;

/// A server's lifecycle history: installs starting, finishing and failing, crashes, reinstalls,
/// suspensions. `skip_install_script` lets an admin create or keep a server without running its
/// cargo's install script.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_table("server_events").await? {
        tx.schema()
            .create("server_events", |table| {
                table.charset("utf8mb4");
                table.collation("utf8mb4_unicode_ci");
                table.id();
                table.foreign_id("server_id").constrained().cascade_on_delete();
                table.foreign_id("user_id").nullable().constrained().null_on_delete();
                table.string("kind");
                table.text("message").nullable();
                table.timestamps();

                table.index(["server_id", "created_at"]);
            })
            .await?;
    }

    if tx.schema().has_column("servers", "skip_install_script").await? {
        return Ok(());
    }

    tx.schema()
        .alter("servers", |table| {
            table.boolean("skip_install_script").default("0");
        })
        .await
}
