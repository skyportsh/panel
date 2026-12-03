//! The Rust migrations must build exactly the schema the PHP panel builds, so the Rust panel can
//! run against an existing panel database.
//!
//! `tests/fixtures/schema/*.txt` are snapshots of a database migrated by the PHP panel
//! (`php artisan migrate`), taken with the matching `*_schema.sql` query. This test compares the
//! SQLite snapshot with the test database. `docs/architecture.md` explains how to compare
//! PostgreSQL and MySQL/MariaDB the same way.

use laravel::db;
use laravel::testing::prelude::*;

/// A test application on a connection that has no schema dump (`database/schema` only has one
/// for `sqlite`), so its in-memory database is built by running every Rust migration (by
/// `refresh_database`, even when `SKYPORT_TEST_DATABASE=unpinned`).
fn without_schema_dump() -> Application {
    app::testing::configure_pinned()
        .with_envs([("DB_CONNECTION", "migrated"), ("DB_URL", "sqlite::memory:")])
        .create()
}

/// Compares the default connection's schema with the PHP panel's SQLite snapshot.
async fn assert_schema_matches_the_php_panel() -> laravel::Result<()> {
    let sql = include_str!("fixtures/schema/sqlite_schema.sql");
    let lines = db::default_connection()?
        .query(laravel::db::sqlx::AssertSqlSafe(sql.to_owned()))
        .select_as::<String>()
        .await?;

    let expected: Vec<&str> = include_str!("fixtures/schema/sqlite.txt").lines().collect();
    let actual: Vec<&str> = lines.iter().map(String::as_str).collect();

    let missing: Vec<_> = expected.iter().filter(|line| !actual.contains(line)).collect();
    let unexpected: Vec<_> = actual.iter().filter(|line| !expected.contains(line)).collect();
    assert!(
        missing.is_empty() && unexpected.is_empty(),
        "schema differs from the PHP panel's\nmissing: {missing:#?}\nunexpected: {unexpected:#?}"
    );

    Ok(())
}

#[laravel::test]
async fn sqlite_schema_matches_the_php_panel(_app: Application) -> laravel::Result<()> {
    assert_schema_matches_the_php_panel().await
}

/// The schema dump only speeds tests up: a database the Rust migrations build from nothing, as on
/// a new install, must be the PHP panel's too.
#[laravel::test(app = without_schema_dump)]
async fn the_rust_migrations_alone_build_the_php_schema(_app: Application) -> laravel::Result<()> {
    assert_eq!(db::default_connection()?.name(), "migrated");
    let recorded = db::query!("SELECT count(*) FROM migrations").select_as::<i64>().await?;
    let files = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/database/migrations"))?
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_name().to_str().is_some_and(|name| name.ends_with(".rs")))
        .count();
    assert_eq!(recorded, vec![i64::try_from(files).unwrap()]);

    assert_schema_matches_the_php_panel().await
}

#[laravel::test]
async fn migrations_are_recorded_under_their_file_names(_app: Application) -> laravel::Result<()> {
    let recorded = db::query!("SELECT migration FROM migrations")
        .select_as::<String>()
        .await?;

    // The file names are the PHP panel's migration names, which existing databases have recorded.
    let files: Vec<String> = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/database/migrations"))?
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_suffix(".rs"))
                .filter(|name| *name != "mod")
                .map(str::to_owned)
        })
        .collect();

    assert!(files.len() >= 40, "found only {} migration files", files.len());
    for name in files {
        assert!(
            recorded.contains(&name),
            "the migration `{name}` is not recorded under its file name"
        );
    }

    Ok(())
}
