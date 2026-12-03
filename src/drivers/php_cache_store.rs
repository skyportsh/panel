use std::collections::HashMap;
use std::time::Duration;

use laravel::cache::Store;
use laravel::db::{self, AnyConnection, Builder, Driver, col, values};

use super::unix_now;

/// The cache in the PHP panel's `cache` and `cache_locks` tables, whose `expiration` is a Unix
/// timestamp. Keys carry the framework's cache prefix, so the PHP panel's serialized entries (under
/// its own prefix) are never read.
#[derive(Debug, Clone)]
pub struct PhpCacheStore {
    connection: Option<String>,
    table: String,
    lock_table: String,
}

impl PhpCacheStore {
    pub fn new(connection: Option<String>, table: impl Into<String>, lock_table: impl Into<String>) -> Self {
        Self {
            connection,
            table: table.into(),
            lock_table: lock_table.into(),
        }
    }

    fn connection(&self) -> laravel::Result<AnyConnection> {
        match &self.connection {
            Some(name) => db::connection(name),
            None => db::default_connection(),
        }
    }

    fn values(&self) -> laravel::Result<Builder> {
        Ok(self.connection()?.table(self.table.as_str()))
    }

    /// Locks stay outside an open transaction so other connections see them, except on SQLite,
    /// which allows one writer.
    fn locks(&self) -> laravel::Result<Builder> {
        let connection = self.connection()?;
        let connection = match connection.driver() {
            Driver::Sqlite => connection,
            _ => connection.outside_transaction(),
        };

        Ok(connection.table(self.lock_table.as_str()))
    }
}

/// When a value written now with `ttl` expires, rounded up to whole seconds. A TTL too long to
/// represent (such as `Duration::MAX`) never expires.
fn expiration(ttl: Duration) -> i64 {
    let seconds = ttl.as_secs().saturating_add(u64::from(ttl.subsec_nanos() > 0));
    unix_now().saturating_add(i64::try_from(seconds).unwrap_or(i64::MAX))
}

impl Store for PhpCacheStore {
    async fn get(&self, key: &str) -> laravel::Result<Option<String>> {
        let row = self
            .values()?
            .filter(col("key").eq(key))
            .select(["value", "expiration"])
            .first::<(String, i64)>()
            .await?;

        Ok(row.and_then(|(value, expires)| (expires > unix_now()).then_some(value)))
    }

    async fn put(&self, key: &str, value: String, ttl: Duration) -> laravel::Result<()> {
        self.put_many(vec![(key.to_owned(), value)], ttl).await
    }

    async fn add(&self, key: &str, value: String, ttl: Duration) -> laravel::Result<bool> {
        let values = self.values()?;
        values
            .clone()
            .filter(col("key").eq(key) & col("expiration").le(unix_now()))
            .delete()
            .await?;
        let inserted = values
            .insert_or_ignore(values! { key: key, value: value, expiration: expiration(ttl) })
            .await?;

        Ok(inserted > 0)
    }

    async fn increment(&self, key: &str, by: i64) -> laravel::Result<Option<i64>> {
        let values = self.values()?.filter(col("key").eq(key));
        loop {
            let row = values
                .clone()
                .select(["value", "expiration"])
                .lock_for_update()
                .first::<(String, i64)>()
                .await?;
            let Some((current, expires)) = row else {
                return Ok(None);
            };
            if expires <= unix_now() {
                return Ok(None);
            }

            let number: i64 = serde_json::from_str(&current)
                .map_err(|_| laravel::Error::msg(format!("the cached value under `{key}` isn't an integer")))?;
            let value = number.saturating_add(by);
            if by == 0 {
                return Ok(Some(value));
            }

            let updated = values
                .clone()
                .filter(col("value").eq(current))
                .update(values! { value: value.to_string() })
                .await?;
            if updated > 0 {
                return Ok(Some(value));
            }
        }
    }

    async fn forget(&self, key: &str) -> laravel::Result<bool> {
        let values = self.values()?.filter(col("key").eq(key));
        let now = unix_now();
        let removed = values.clone().filter(col("expiration").gt(now)).delete().await?;
        values.filter(col("expiration").le(now)).delete().await?;

        Ok(removed > 0)
    }

    async fn flush(&self) -> laravel::Result<()> {
        self.values()?.delete().await?;

        Ok(())
    }

    async fn compare_and_swap(
        &self,
        key: &str,
        current: Option<&str>,
        new: String,
        ttl: Duration,
    ) -> laravel::Result<bool> {
        let Some(current) = current else {
            return self.add(key, new, ttl).await;
        };

        let swapped = self
            .values()?
            .filter(col("key").eq(key) & col("value").eq(current) & col("expiration").gt(unix_now()))
            .update(values! { value: new, expiration: expiration(ttl) })
            .await?;

        Ok(swapped > 0)
    }

    async fn many(&self, keys: &[String]) -> laravel::Result<Vec<Option<String>>> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }

        let now = unix_now();
        let found: HashMap<String, String> = self
            .values()?
            .select(["key", "value", "expiration"])
            .filter(col("key").is_in(keys))
            .get::<(String, String, i64)>()
            .await?
            .into_iter()
            .filter(|(_, _, expires)| *expires > now)
            .map(|(key, value, _)| (key, value))
            .collect();

        Ok(keys.iter().map(|key| found.get(key).cloned()).collect())
    }

    async fn put_many(&self, entries: Vec<(String, String)>, ttl: Duration) -> laravel::Result<()> {
        // One statement can't change a row twice, so a repeated key keeps its last value.
        let mut unique: Vec<(String, String)> = Vec::with_capacity(entries.len());
        for (key, value) in entries {
            match unique.iter_mut().find(|(existing, _)| *existing == key) {
                Some(entry) => entry.1 = value,
                None => unique.push((key, value)),
            }
        }
        if unique.is_empty() {
            return Ok(());
        }

        let expires = expiration(ttl);
        let rows: Vec<_> = unique
            .into_iter()
            .map(|(key, value)| values! { key: key, value: value, expiration: expires })
            .collect();
        self.values()?.upsert(rows, ["key"], ["value", "expiration"]).await?;

        Ok(())
    }

    async fn prune(&self) -> laravel::Result<bool> {
        let now = unix_now();
        self.values()?.filter(col("expiration").le(now)).delete().await?;
        self.locks()?.filter(col("expiration").le(now)).delete().await?;

        Ok(true)
    }

    async fn acquire_lock(&self, name: &str, owner: &str, ttl: Duration) -> laravel::Result<bool> {
        let locks = self.locks()?;
        let expires = expiration(ttl);
        let inserted = locks
            .insert_or_ignore(values! { key: name, owner: owner, expiration: expires })
            .await?;

        let acquired = inserted > 0
            || locks
                .filter(col("key").eq(name) & col("expiration").le(unix_now()))
                .update(values! { owner: owner, expiration: expires })
                .await?
                > 0;

        Ok(acquired)
    }

    async fn release_lock(&self, name: &str, owner: &str) -> laravel::Result<bool> {
        let released = self
            .locks()?
            .filter(col("key").eq(name) & col("owner").eq(owner) & col("expiration").gt(unix_now()))
            .delete()
            .await?;

        Ok(released > 0)
    }

    async fn force_release_lock(&self, name: &str) -> laravel::Result<()> {
        self.locks()?.filter(col("key").eq(name)).delete().await?;

        Ok(())
    }

    async fn refresh_lock(&self, name: &str, owner: &str, ttl: Duration) -> laravel::Result<bool> {
        let refreshed = self
            .locks()?
            .filter(col("key").eq(name) & col("owner").eq(owner) & col("expiration").gt(unix_now()))
            .update(values! { expiration: expiration(ttl) })
            .await?;

        Ok(refreshed > 0)
    }

    async fn lock_owner(&self, name: &str) -> laravel::Result<Option<String>> {
        self.locks()?
            .filter(col("key").eq(name) & col("expiration").gt(unix_now()))
            .use_write_connection()
            .value("owner")
            .await
    }
}
