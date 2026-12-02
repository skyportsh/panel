use std::time::Duration;

use laravel::db::{self, Builder, col, values};
use laravel::session::{Identity, SessionStore, Write};

use super::unix_now;

/// The marker in front of every payload this store writes. The PHP panel's payloads are
/// base64-encoded PHP serializations the Rust panel can't read, so a row without the marker reads
/// as a missing session: its user signs in again.
const PAYLOAD_PREFIX: &str = "rs1:";

/// Sessions in the PHP panel's `sessions` table, whose `last_activity` is a Unix timestamp.
///
/// Because the table keeps the user's ID, IP address, user agent and last activity like PHP's,
/// the settings page lists sessions from either panel.
#[derive(Debug, Clone)]
pub struct PhpSessionStore {
    connection: Option<String>,
    table: String,
}

impl PhpSessionStore {
    pub fn new(connection: Option<String>, table: impl Into<String>) -> Self {
        Self {
            connection,
            table: table.into(),
        }
    }

    fn sessions(&self) -> laravel::Result<Builder> {
        let connection = match &self.connection {
            Some(name) => db::connection(name)?,
            None => db::default_connection()?,
        };

        Ok(connection.table(self.table.as_str()))
    }
}

impl SessionStore for PhpSessionStore {
    async fn read(&self, id: &str, lifetime: Duration) -> laravel::Result<Option<String>> {
        let payload: Option<String> = self
            .sessions()?
            .filter(col("id").eq(id) & col("last_activity").ge(idle_since(lifetime)))
            .use_write_connection()
            .value("payload")
            .await?;

        Ok(payload.and_then(|payload| payload.strip_prefix(PAYLOAD_PREFIX).map(str::to_owned)))
    }

    async fn write(
        &self,
        id: &str,
        payload: String,
        _lifetime: Duration,
        identity: &Identity,
        write: Write,
    ) -> laravel::Result<()> {
        let sessions = self.sessions()?;
        let user_id = identity.user_id().and_then(serde_json::Value::as_i64);
        let row = values! {
            user_id: user_id,
            ip_address: identity.ip_address().map(|ip| ip.to_string()),
            user_agent: identity.user_agent(),
            payload: format!("{PAYLOAD_PREFIX}{payload}"),
            last_activity: unix_now(),
        };

        // Only update a session that was read, so a request in flight during a logout can't store
        // it again.
        match write {
            Write::Existing => sessions.filter(col("id").eq(id)).update(row).await?,
            Write::New => {
                let updates = ["user_id", "ip_address", "user_agent", "payload", "last_activity"];
                sessions.upsert(row.set("id", id), ["id"], updates).await?
            }
        };

        Ok(())
    }

    async fn destroy(&self, id: &str) -> laravel::Result<()> {
        self.sessions()?.filter(col("id").eq(id)).delete().await?;

        Ok(())
    }

    async fn destroy_others(&self, user_id: &serde_json::Value, except: &str) -> laravel::Result<()> {
        let Some(user_id) = user_id.as_i64() else {
            return Ok(());
        };
        self.sessions()?
            .filter(col("user_id").eq(user_id) & col("id").ne(except))
            .delete()
            .await?;

        Ok(())
    }

    async fn collect_garbage(&self, lifetime: Duration) -> laravel::Result<()> {
        self.sessions()?
            .filter(col("last_activity").lt(idle_since(lifetime)))
            .delete()
            .await?;

        Ok(())
    }
}

/// The Unix time before which a session has been idle longer than `lifetime`.
fn idle_since(lifetime: Duration) -> i64 {
    unix_now().saturating_sub(i64::try_from(lifetime.as_secs()).unwrap_or(i64::MAX))
}
