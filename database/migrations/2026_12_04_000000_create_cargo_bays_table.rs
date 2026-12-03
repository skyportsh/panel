use laravel::db::AnyTransaction;

/// Cargo bays group cargo, as Pterodactyl's nests group eggs. A bay made for a depot category
/// remembers it, so cargo installed from that category lands in it.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_table("cargo_bays").await? {
        tx.schema()
            .create("cargo_bays", |table| {
                table.charset("utf8mb4");
                table.collation("utf8mb4_unicode_ci");
                table.id();
                table.string("name").unique();
                table.text("description").nullable();
                table.string("depot_category").nullable().unique();
                table.timestamps();
            })
            .await?;
    }

    if tx.schema().has_column("cargos", "cargo_bay_id").await? {
        return Ok(());
    }

    tx.schema()
        .alter("cargos", |table| {
            table.foreign_id("cargo_bay_id").nullable().constrained().null_on_delete();
        })
        .await
}
