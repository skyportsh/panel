//! Mirrors the PHP data migration: at most one server keeps each primary `allocation_id` (the
//! allocation's current owner, else the lowest server id), then `allocations.server_id` follows
//! `servers.allocation_id`. Written as set-based SQL that MySQL also accepts (it can't read the
//! table it updates, except through a derived table).
use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let schema_ready = tx.schema().has_table("servers").await?
        && tx.schema().has_table("allocations").await?
        && tx.schema().has_column("servers", "allocation_id").await?
        && tx.schema().has_column("allocations", "server_id").await?;
    if !schema_ready {
        return Ok(());
    }

    tx.query(
        "UPDATE servers SET allocation_id = NULL
         WHERE allocation_id IS NOT NULL
           AND id <> COALESCE(
             (SELECT a.server_id FROM allocations a
               WHERE a.id = servers.allocation_id
                 AND a.server_id IN (SELECT s2.id FROM (SELECT id, allocation_id FROM servers) s2
                                      WHERE s2.allocation_id = servers.allocation_id)),
             (SELECT MIN(s3.id) FROM (SELECT id, allocation_id FROM servers) s3
               WHERE s3.allocation_id = servers.allocation_id)
           )",
    )
    .statement()
    .await?;

    tx.query(
        "UPDATE allocations SET server_id = (SELECT s.id FROM servers s WHERE s.allocation_id = allocations.id)
         WHERE id IN (SELECT allocation_id FROM servers WHERE allocation_id IS NOT NULL)",
    )
    .statement()
    .await?;

    Ok(())
}
