//! Mirrors `0001_01_01_000002_create_jobs_table.php` (`INT UNSIGNED` Unix timestamps in `jobs`,
//! `uuid`/`exception` in `failed_jobs`). `drivers::PhpDatabaseQueue` works directly on this
//! schema so existing PHP panel databases migrate without altering `jobs`.
use laravel::db::{AnyTransaction, Driver};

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

    if tx.driver() == Driver::Sqlite {
        // The schema builder writes `current_timestamp`; PHP's SQLite schema has
        // `CURRENT_TIMESTAMP`, which SQLite keeps as written.
        tx.query(
            r#"CREATE TABLE "failed_jobs"(
  "id" integer primary key autoincrement not null,
  "uuid" varchar not null,
  "connection" text not null,
  "queue" text not null,
  "payload" text not null,
  "exception" text not null,
  "failed_at" datetime not null default CURRENT_TIMESTAMP
)"#,
        )
        .statement()
        .await?;
        tx.query(r#"CREATE UNIQUE INDEX "failed_jobs_uuid_unique" on "failed_jobs"("uuid")"#)
            .statement()
            .await?;
        return Ok(());
    }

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
