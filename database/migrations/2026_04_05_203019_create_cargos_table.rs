use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("cargos", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.string("name").unique();
            table.string("slug").unique();
            table.string("author");
            table.text("description").nullable();
            table.string("source_type").default("native");
            table.long_text("cargofile");
            table.json("definition");
            table.timestamps();
        })
        .await
}
