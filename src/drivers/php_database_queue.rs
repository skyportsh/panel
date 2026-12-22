use std::time::Duration;

use laravel::config::queue::FailedJobs;
use laravel::db::{self, AnyConnection, Builder, Condition, Values, col, values};
use laravel::queue::{Driver, Failed, LEASE, QueueSizes, Reservation, ReservedJob};
use laravel::time::Timestamp;

use super::unix_now;

/// Maximum rows inserted in a single `INSERT` statement during `bulk`.
const BULK_ROWS: usize = 500;
/// Candidate rows fetched per reservation round to avoid lock contention.
const CANDIDATES: u64 = 5;

/// Queue driver over the PHP panel's `jobs` (and `failed_jobs`) tables, where
/// `available_at`, `created_at`, and `reserved_at` are Unix timestamps stored in
/// `INT(10) UNSIGNED` / `INTEGER` columns.
///
/// The framework's built-in `database` driver binds those columns as `jiff::Timestamp`
/// (`DATETIME`/`TIMESTAMP`), which MariaDB/MySQL casts to `YYYYMMDDHHMMSS`
/// (`1264 Out of range` on `INT(10) UNSIGNED`) and PostgreSQL rejects.
#[derive(Debug, Clone)]
pub struct PhpDatabaseQueue {
    name: String,
    connection: Option<String>,
    table: String,
}

impl PhpDatabaseQueue {
    pub fn new(name: impl Into<String>, connection: Option<String>, table: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            connection,
            table: table.into(),
        }
    }

    fn connection(&self) -> laravel::Result<AnyConnection> {
        connection(self.connection.as_deref())
    }

    fn table(&self) -> laravel::Result<Builder> {
        Ok(self.connection()?.table(self.table.as_str()))
    }
}

fn connection(name: Option<&str>) -> laravel::Result<AnyConnection> {
    match name {
        Some(name) => db::connection(name),
        None => db::default_connection(),
    }
}

impl Driver for PhpDatabaseQueue {
    type Job = PhpReservedJob;

    async fn push(&self, queue: &str, payload: String, delay: Duration) -> laravel::Result<()> {
        let now = unix_now();
        self.table()?
            .insert(job_row(queue, payload, later(now, delay), now))
            .await?;

        Ok(())
    }

    async fn reserve(&self, queues: &[String]) -> laravel::Result<Option<PhpReservedJob>> {
        let table = QueueTable {
            name: self.name.clone(),
            connection: self.connection()?,
            builder: self.table()?,
        };
        for queue in queues {
            if let Some(job) = table.reserve(queue).await? {
                return Ok(Some(job));
            }
        }

        Ok(None)
    }

    async fn clear(&self, queue: &str) -> laravel::Result<u64> {
        self.table()?.filter(col("queue").eq(queue)).delete().await
    }

    async fn bulk(&self, queue: &str, payloads: Vec<String>) -> laravel::Result<()> {
        let table = self.table()?;
        let now = unix_now();
        let mut payloads = payloads.into_iter().peekable();
        while payloads.peek().is_some() {
            let rows: Vec<Values> = payloads
                .by_ref()
                .take(BULK_ROWS)
                .map(|payload| job_row(queue, payload, now, now))
                .collect();
            table.insert(rows).await?;
        }

        Ok(())
    }

    async fn sizes(&self, queue: &str) -> laravel::Result<Option<QueueSizes>> {
        let now = unix_now();
        let jobs = self.table()?.filter(col("queue").eq(queue)).use_write_connection();
        let pending = jobs.clone().filter(available(now));
        let delayed = jobs
            .clone()
            .filter(col("reserved_at").is_null() & col("available_at").gt(now));
        let reserved = jobs.filter(col("reserved_at").gt(lease_start(now)));

        let oldest_created_at = pending.clone().order_by("id").value::<i64>("created_at").await?;
        let oldest_pending = oldest_created_at.and_then(|seconds| Timestamp::from_second(seconds).ok());

        Ok(Some(QueueSizes {
            pending: pending.count().await?,
            delayed: delayed.count().await?,
            reserved: reserved.count().await?,
            oldest_pending,
            approximate: false,
        }))
    }
}

fn job_row(queue: &str, payload: String, available_at: i64, created_at: i64) -> Values {
    values! {
        queue: queue,
        payload: payload,
        attempts: 0,
        available_at: available_at,
        created_at: created_at,
    }
}

fn available(now: i64) -> Condition {
    (col("reserved_at").is_null() & col("available_at").le(now)) | col("reserved_at").le(lease_start(now))
}

fn lease_start(now: i64) -> i64 {
    let lease_secs = i64::try_from(LEASE.as_secs()).unwrap_or(i64::MAX);
    now.saturating_sub(lease_secs)
}

fn later(now: i64, delay: Duration) -> i64 {
    let seconds = delay.as_secs().saturating_add(u64::from(delay.subsec_nanos() > 0));
    now.saturating_add(i64::try_from(seconds).unwrap_or(i64::MAX))
}

#[derive(Clone)]
struct QueueTable {
    name: String,
    connection: AnyConnection,
    builder: Builder,
}

impl QueueTable {
    fn attempt(&self, id: i64, attempts: i64) -> Builder {
        self.builder
            .clone()
            .filter(col("id").eq(id) & col("attempts").eq(attempts))
    }

    async fn reserve(&self, queue: &str) -> laravel::Result<Option<PhpReservedJob>> {
        loop {
            let now = unix_now();
            let candidates: Vec<(i64, i64)> = self
                .builder
                .clone()
                .select(["id", "attempts"])
                .filter(col("queue").eq(queue) & available(now))
                .order_by("id")
                .limit(CANDIDATES)
                .use_write_connection()
                .get()
                .await?;
            if candidates.is_empty() {
                return Ok(None);
            }

            for (id, attempts) in candidates {
                if let Some(reserved) = self.claim(id, attempts, now).await? {
                    return Ok(Some(reserved));
                }
            }
        }
    }

    async fn claim(&self, id: i64, attempts: i64, now: i64) -> laravel::Result<Option<PhpReservedJob>> {
        let claimed = self
            .attempt(id, attempts)
            .filter(available(now))
            .update(values! { attempts: col("attempts") + 1, reserved_at: now })
            .await?;
        if claimed == 0 {
            return Ok(None);
        }

        let row = self
            .attempt(id, attempts + 1)
            .select(["queue", "payload"])
            .use_write_connection()
            .first::<(String, String)>()
            .await?;
        let Some((queue, payload)) = row else {
            return Ok(None);
        };

        Ok(Some(PhpReservedJob {
            table: self.clone(),
            id,
            queue,
            payload,
            attempts: u32::try_from((attempts + 1).max(0)).unwrap_or(u32::MAX),
        }))
    }
}

pub struct PhpReservedJob {
    table: QueueTable,
    id: i64,
    queue: String,
    payload: String,
    attempts: u32,
}

impl PhpReservedJob {
    fn reservation(&self) -> Builder {
        self.table.attempt(self.id, i64::from(self.attempts))
    }
}

impl ReservedJob for PhpReservedJob {
    fn queue(&self) -> &str {
        &self.queue
    }

    fn payload(&self) -> &str {
        &self.payload
    }

    fn attempts(&self) -> u32 {
        self.attempts
    }

    async fn renew(&self) -> laravel::Result<Reservation> {
        let renewed = self
            .reservation()
            .filter(!col("reserved_at").is_null())
            .update(values! { reserved_at: unix_now() })
            .await?;

        Ok(held_if(renewed > 0))
    }

    async fn delete(&self) -> laravel::Result<Reservation> {
        let deleted = self.reservation().delete().await?;

        Ok(held_if(deleted > 0))
    }

    async fn release(&self, delay: Duration) -> laravel::Result<Reservation> {
        let released = self
            .reservation()
            .update(values! {
                reserved_at: None::<i64>,
                available_at: later(unix_now(), delay),
            })
            .await?;

        Ok(held_if(released > 0))
    }

    async fn fail(&self, error: &laravel::Error) -> laravel::Result<Failed> {
        // A failed insert must leave the job recoverable on the queue.
        self.table
            .connection
            .transaction(async |_tx| {
                if self.delete().await? == Reservation::Lost {
                    return Ok(Failed::Lost);
                }

                let FailedJobs::Database(config) = &laravel::config().queue.failed else {
                    return Ok(Failed::Removed);
                };
                let uuid = extract_job_uuid(&self.payload).unwrap_or_else(|| format!("job-{}", self.id));
                connection(config.connection.as_deref())?
                    .table(config.table.as_str())
                    .insert(values! {
                        uuid: uuid,
                        connection: self.table.name.as_str(),
                        queue: self.queue.as_str(),
                        payload: self.payload.as_str(),
                        exception: error.to_string(),
                        failed_at: laravel::now().timestamp(),
                    })
                    .await?;
                Ok(Failed::Kept)
            })
            .await
    }
}

fn held_if(held: bool) -> Reservation {
    if held { Reservation::Held } else { Reservation::Lost }
}

fn extract_job_uuid(payload: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(payload)
        .ok()
        .and_then(|value| value.get("id")?.as_str().map(str::to_owned))
}
