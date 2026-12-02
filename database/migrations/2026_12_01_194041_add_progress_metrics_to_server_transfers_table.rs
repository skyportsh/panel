use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_table("server_transfers").await? {
        return Ok(());
    }

    let mut previous = "progress";
    for column in ["bytes_done", "bytes_total", "bytes_per_second"] {
        if !tx.schema().has_column("server_transfers", column).await? {
            tx.schema()
                .alter("server_transfers", |table| {
                    table.big_integer(column).unsigned().nullable().after(previous);
                })
                .await?;
        }
        previous = column;
    }

    Ok(())
}
