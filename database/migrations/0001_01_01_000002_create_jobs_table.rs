//! Mirrors `0001_01_01_000002_create_jobs_table.php`. The Rust panel runs no queued jobs
//! (`QUEUE_CONNECTION=sync`); the tables exist so the schema matches the PHP panel's.
use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("jobs", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.string("queue").index();
            table.long_text("payload");
            table.tiny_integer("attempts").unsigned();
            table.integer("reserved_at").unsigned().nullable();
            table.integer("available_at").unsigned();
            table.integer("created_at").unsigned();
        })
        .await?;

    tx.schema()
        .create("job_batches", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.string("id").primary();
            table.string("name");
            table.integer("total_jobs");
            table.integer("pending_jobs");
            table.integer("failed_jobs");
            table.long_text("failed_job_ids");
            table.medium_text("options").nullable();
            table.integer("cancelled_at").nullable();
            table.integer("created_at");
            table.integer("finished_at").nullable();
        })
        .await?;

    tx.schema()
        .create("failed_jobs", |table| {
            table.charset("utf8mb4");
            table.collation("utf8mb4_unicode_ci");
            table.id();
            table.string("uuid").unique();
            table.text("connection");
            table.text("queue");
            table.long_text("payload");
            table.long_text("exception");
            table.timestamp("failed_at").use_current();
        })
        .await
}
