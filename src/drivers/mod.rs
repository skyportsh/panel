//! Session, cache, and queue drivers over the PHP panel's `sessions`, `cache`, `cache_locks`,
//! `jobs`, and `failed_jobs` tables.
//!
//! The framework's own `database` drivers expect timestamp columns, while the PHP panel's tables
//! keep Unix timestamps in integer columns. These drivers replace the built-in `database` drivers
//! (`SESSION_DRIVER=database`, `CACHE_STORE=database`, `QUEUE_CONNECTION=database`), so an existing
//! `.env` and PHP database schema keep working.
//!
//! `mail` adds the PHP panel's `smtp` and `sendmail` mail transports.

pub mod mail;
mod php_cache_store;
mod php_database_queue;
mod php_session_store;

pub use php_cache_store::PhpCacheStore;
pub use php_database_queue::PhpDatabaseQueue;
pub use php_session_store::PhpSessionStore;

/// The current Unix time in seconds on the application's clock, which tests can travel.
pub(crate) fn unix_now() -> i64 {
    laravel::now().timestamp().as_second()
}
