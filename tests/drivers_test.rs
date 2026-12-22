//! The session, cache, and queue drivers over the PHP panel's tables.

use std::time::Duration;

use app::drivers::{PhpCacheStore, PhpDatabaseQueue, PhpSessionStore};
use app::models::User;
use laravel::cache::Store;
use laravel::db;
use laravel::queue::{Driver, Failed, LEASE, Reservation, ReservedJob};
use laravel::session::{Identity, SessionStore, Write};
use laravel::testing::prelude::*;
use laravel::time::ToSpan;

fn app_with_database_drivers() -> Application {
    app::testing::configure()
        .with_envs([
            ("SESSION_DRIVER", "database"),
            ("CACHE_STORE", "database"),
            ("QUEUE_CONNECTION", "database"),
        ])
        .create()
}

#[laravel::test(app = app_with_database_drivers)]
async fn cache_rows_use_unix_expirations(_app: Application) -> laravel::Result<()> {
    laravel::cache::put("greeting", "hello", 1.minute()).await?;

    assert_eq!(
        laravel::cache::get::<String>("greeting").await?.as_deref(),
        Some("hello")
    );
    let expiration = db::query!("SELECT expiration FROM cache")
        .scalar::<i64>()
        .await?
        .unwrap_or_default();
    let now = laravel::now().timestamp().as_second();
    assert!(
        (now + 59..=now + 61).contains(&expiration),
        "expiration {expiration} isn't a minute from {now}"
    );

    // Partial seconds round up, so a value never expires early.
    let store = PhpCacheStore::new(None, "cache", "cache_locks");
    for (ttl, seconds) in [
        (Duration::from_millis(1), 1),
        (Duration::from_millis(1500), 2),
        (Duration::from_secs(5), 5),
    ] {
        let before = laravel::now().timestamp().as_second();
        store.put("rounded", "1".into(), ttl).await?;
        let after = laravel::now().timestamp().as_second();
        let expiration = db::query!("SELECT expiration FROM cache WHERE key LIKE '%rounded'")
            .scalar::<i64>()
            .await?
            .unwrap_or_default();
        assert!(
            (before + seconds..=after + seconds).contains(&expiration),
            "{ttl:?} expires at {expiration}, not {seconds}s after {before}"
        );
    }

    Ok(())
}

#[laravel::test(app = app_with_database_drivers)]
async fn cache_entries_expire(app: Application) -> laravel::Result<()> {
    laravel::cache::put("short", 1, 10.seconds()).await?;
    assert_eq!(laravel::cache::increment("short", 2).await?, Some(3));

    app.travel(11.seconds());

    assert_eq!(laravel::cache::get::<i64>("short").await?, None);
    assert_eq!(laravel::cache::increment("short", 1).await?, None);
    assert!(laravel::cache::add("short", 5, 10.seconds()).await?);
    assert!(!laravel::cache::add("short", 6, 10.seconds()).await?);
    assert!(laravel::cache::forget("short").await?);
    assert!(!laravel::cache::forget("short").await?);

    Ok(())
}

#[laravel::test(app = app_with_database_drivers)]
async fn cache_store_operations(_app: Application) -> laravel::Result<()> {
    let store = PhpCacheStore::new(None, "cache", "cache_locks");
    let ttl = Duration::from_secs(60);

    store
        .put_many(
            vec![
                ("a".into(), "1".into()),
                ("b".into(), "2".into()),
                ("a".into(), "3".into()),
            ],
            ttl,
        )
        .await?;
    assert_eq!(
        store.many(&["a".into(), "b".into(), "c".into()]).await?,
        vec![Some("3".into()), Some("2".into()), None]
    );
    assert!(store.many(&[]).await?.is_empty());

    assert!(store.compare_and_swap("a", Some("3"), "4".into(), ttl).await?);
    assert!(!store.compare_and_swap("a", Some("3"), "5".into(), ttl).await?);
    assert!(store.compare_and_swap("new", None, "1".into(), ttl).await?);
    assert_eq!(store.get("a").await?.as_deref(), Some("4"));

    assert!(store.acquire_lock("job", "me", ttl).await?);
    assert!(!store.acquire_lock("job", "you", ttl).await?);
    assert_eq!(store.lock_owner("job").await?.as_deref(), Some("me"));
    assert!(store.refresh_lock("job", "me", ttl).await?);
    assert!(!store.release_lock("job", "you").await?);
    assert!(store.release_lock("job", "me").await?);
    assert!(store.acquire_lock("job", "you", ttl).await?);
    store.force_release_lock("job").await?;
    assert_eq!(store.lock_owner("job").await?, None);

    // A TTL too long to represent keeps the value instead of expiring it at once.
    store.put("kept", "1".into(), Duration::MAX).await?;
    assert_eq!(store.get("kept").await?.as_deref(), Some("1"));

    assert!(store.prune().await?);
    store.flush().await?;
    assert_eq!(store.get("b").await?, None);

    Ok(())
}

#[laravel::test(app = app_with_database_drivers)]
async fn sessions_round_trip_with_integer_activity(app: Application) -> laravel::Result<()> {
    let store = PhpSessionStore::new(None, "sessions");
    let lifetime = Duration::from_secs(120 * 60);

    store
        .write("abc", "payload".into(), lifetime, &Identity::default(), Write::New)
        .await?;

    assert_eq!(store.read("abc", lifetime).await?.as_deref(), Some("payload"));
    let stored = db::query!("SELECT payload FROM sessions WHERE id = 'abc'")
        .scalar::<String>()
        .await?;
    assert_eq!(stored.as_deref(), Some("rs1:payload"));

    app.travel(121.minutes());
    assert_eq!(store.read("abc", lifetime).await?, None);
    store.collect_garbage(lifetime).await?;
    app.assert_database_missing("sessions", json!({ "id": "abc" })).await;

    Ok(())
}

#[laravel::test(app = app_with_database_drivers)]
async fn php_session_payloads_read_as_missing(_app: Application) -> laravel::Result<()> {
    let now = laravel::now().timestamp().as_second();
    db::query!(
        "INSERT INTO sessions (id, payload, last_activity) VALUES ('php', 'YToxOntzOjY6Il90b2tlbiI7fQ==', {now})"
    )
    .insert()
    .await?;

    let store = PhpSessionStore::new(None, "sessions");
    assert_eq!(store.read("php", Duration::from_secs(60)).await?, None);

    Ok(())
}

#[laravel::test(app = app_with_database_drivers)]
async fn existing_writes_do_not_resurrect_destroyed_sessions(_app: Application) -> laravel::Result<()> {
    let store = PhpSessionStore::new(None, "sessions");
    let lifetime = Duration::from_secs(60);

    store
        .write("gone", "x".into(), lifetime, &Identity::default(), Write::New)
        .await?;
    store.destroy("gone").await?;
    store
        .write("gone", "y".into(), lifetime, &Identity::default(), Write::Existing)
        .await?;

    assert_eq!(store.read("gone", lifetime).await?, None);

    Ok(())
}

#[laravel::test(app = app_with_database_drivers)]
async fn destroying_other_sessions_keeps_the_current_one(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let other = User::factory().create().await?;
    let now = laravel::now().timestamp().as_second();
    for (id, owner) in [("current", user.id), ("old", user.id), ("someone-else", other.id)] {
        db::query!("INSERT INTO sessions (id, user_id, payload, last_activity) VALUES ({id}, {owner}, 'rs1:x', {now})")
            .insert()
            .await?;
    }

    PhpSessionStore::new(None, "sessions")
        .destroy_others(&json!(user.id), "current")
        .await?;

    app.assert_database_has("sessions", json!({ "id": "current" })).await;
    app.assert_database_missing("sessions", json!({ "id": "old" })).await;
    app.assert_database_has("sessions", json!({ "id": "someone-else" }))
        .await;

    Ok(())
}

#[laravel::test(app = app_with_database_drivers)]
async fn queue_rows_use_unix_timestamps_and_work_with_php_schema(app: Application) -> laravel::Result<()> {
    let driver = PhpDatabaseQueue::new("database", None, "jobs");
    let before = laravel::now().timestamp().as_second();

    driver
        .push(
            "default",
            r#"{"id":"01950000-0000-7000-8000-000000000001"}"#.into(),
            Duration::ZERO,
        )
        .await?;
    driver
        .push(
            "default",
            r#"{"id":"01950000-0000-7000-8000-000000000002"}"#.into(),
            Duration::from_millis(1500),
        )
        .await?;

    let (available_at, created_at): (i64, i64) = db::default_connection()?
        .table("jobs")
        .select(["available_at", "created_at"])
        .order_by("id")
        .first()
        .await?
        .expect("first job row");
    assert!((before..=before + 1).contains(&available_at));
    assert!((before..=before + 1).contains(&created_at));
    assert!(u32::try_from(available_at).is_ok(), "fits INT(10) UNSIGNED");

    let sizes = driver.sizes("default").await?.expect("sizes");
    assert_eq!((sizes.pending, sizes.delayed, sizes.reserved), (1, 1, 0));
    assert_eq!(sizes.oldest_pending.map(|ts| ts.as_second()), Some(created_at));

    let queues = vec!["default".to_owned()];
    let job = driver.reserve(&queues).await?.expect("pending job");
    assert_eq!(job.attempts(), 1);
    assert!(driver.reserve(&queues).await?.is_none());

    assert_eq!(job.renew().await?, Reservation::Held);
    let sizes = driver.sizes("default").await?.expect("sizes");
    assert_eq!((sizes.pending, sizes.delayed, sizes.reserved), (0, 1, 1));

    // Once the lease lapses, another worker can reclaim the job.
    app.travel((LEASE.as_secs() as i64 + 1).seconds());
    let reclaimed = driver.reserve(&queues).await?.expect("reclaimed job");
    assert_eq!(reclaimed.attempts(), 2);
    assert_eq!(job.renew().await?, Reservation::Lost);
    assert_eq!(job.delete().await?, Reservation::Lost);

    assert_eq!(reclaimed.release(Duration::from_secs(10)).await?, Reservation::Held);
    app.travel(11.seconds());
    let retried = driver.reserve(&queues).await?.expect("released job");
    assert_eq!(retried.attempts(), 3);
    assert_eq!(retried.fail(&laravel::Error::msg("boom")).await?, Failed::Kept);
    app.assert_database_has(
        "failed_jobs",
        json!({
            "uuid": "01950000-0000-7000-8000-000000000001",
            "connection": "database",
            "queue": "default",
            "exception": "boom",
        }),
    )
    .await;

    // A duplicate failure UUID makes the insert fail. The deletion must roll back.
    driver
        .push("duplicate", retried.payload().to_owned(), Duration::ZERO)
        .await?;
    let duplicate = driver.reserve(&["duplicate".into()]).await?.expect("duplicate job");
    assert!(duplicate.fail(&laravel::Error::msg("duplicate")).await.is_err());
    assert_eq!(duplicate.delete().await?, Reservation::Held);

    let delayed = driver.reserve(&queues).await?.expect("delayed job");
    assert_eq!(delayed.delete().await?, Reservation::Held);
    driver.bulk("default", vec!["{}".into(), "{}".into()]).await?;
    assert_eq!(driver.clear("default").await?, 2);

    Ok(())
}

#[laravel::test(app = app_with_database_drivers)]
async fn registered_database_queue_driver_dispatches_integer_timestamps(_app: Application) -> laravel::Result<()> {
    app::services::server_transfer::CleanupTransferSource { transfer_id: 42 }
        .dispatch()
        .await?;

    let (queue, available_at, created_at): (String, i64, i64) = db::default_connection()?
        .table("jobs")
        .select(["queue", "available_at", "created_at"])
        .first()
        .await?
        .expect("dispatched job");
    assert_eq!(queue, "default");
    assert!(u32::try_from(available_at).is_ok());
    assert!(u32::try_from(created_at).is_ok());

    Ok(())
}
