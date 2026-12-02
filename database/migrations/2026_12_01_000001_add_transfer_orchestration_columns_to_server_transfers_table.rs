use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_table("server_transfers").await? {
        return Ok(());
    }

    if !tx.schema().has_column("server_transfers", "archive_sha256").await? {
        tx.schema()
            .alter("server_transfers", |table| {
                table.string("archive_sha256").length(64).nullable().after("archive_size_bytes");
            })
            .await?;
    }
    if !tx.schema().has_column("server_transfers", "target_prepared_at").await? {
        tx.schema()
            .alter("server_transfers", |table| {
                table.timestamp("target_prepared_at").nullable().after("progress");
            })
            .await?;
    }

    Ok(())
}
