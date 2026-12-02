use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_table("server_transfers").await? {
        return Ok(());
    }

    for column in ["source_cleaned_at", "source_cleanup_outcome", "source_cleanup_attempts", "source_cleanup_error"] {
        if tx.schema().has_column("server_transfers", column).await? {
            continue;
        }
        tx.schema()
            .alter("server_transfers", |table| match column {
                "source_cleaned_at" => {
                    table.timestamp(column).nullable().after("target_prepared_at");
                }
                "source_cleanup_outcome" => {
                    table.string(column).length(16).nullable().after("source_cleaned_at");
                }
                "source_cleanup_attempts" => {
                    table.small_integer(column).unsigned().default("0").after("source_cleanup_outcome");
                }
                _ => {
                    table.text(column).nullable().after("source_cleanup_attempts");
                }
            })
            .await?;
    }

    Ok(())
}
