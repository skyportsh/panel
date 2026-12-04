use laravel::db::AnyTransaction;

/// Depot updates: which depot entry and version each cargo came from, the history of installs and
/// updates, and the latest depot index the panel fetched.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_column("cargos", "depot_key").await? {
        tx.schema()
            .alter("cargos", |table| {
                table.string("depot_key").nullable().index();
                table.integer("depot_version").nullable();
            })
            .await?;
    }

    if !tx.schema().has_table("depot_updates").await? {
        tx.schema()
            .create("depot_updates", |table| {
                table.charset("utf8mb4");
                table.collation("utf8mb4_unicode_ci");
                table.id();
                table.foreign_id("cargo_id").nullable().constrained().null_on_delete();
                table.foreign_id("user_id").nullable().constrained().null_on_delete();
                table.string("cargo_name");
                table.string("depot_key");
                // `installed` or `updated`.
                table.string("action");
                table.integer("from_version").nullable();
                table.integer("to_version");
                table.json("changes");
                table.timestamps();

                table.index(["created_at"]);
            })
            .await?;
    }

    if !tx.schema().has_table("depot_snapshots").await? {
        tx.schema()
            .create("depot_snapshots", |table| {
                table.charset("utf8mb4");
                table.collation("utf8mb4_unicode_ci");
                table.id();
                table.long_text("body");
                table.string("commit").nullable();
                table.timestamp("generated_at").nullable();
                table.timestamps();
            })
            .await?;
    }

    Ok(())
}
