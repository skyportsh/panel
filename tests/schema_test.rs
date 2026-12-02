//! The Rust migrations must build exactly the schema the PHP panel builds, so the Rust panel can
//! run against an existing panel database.
//!
//! `tests/fixtures/schema/*.txt` are snapshots of a database migrated by the PHP panel
//! (`php artisan migrate`), taken with the matching `*_schema.sql` query. This test compares the
//! SQLite snapshot with the test database. `docs/rust-port.md` explains how to compare
//! PostgreSQL and MySQL/MariaDB the same way.

use laravel::db;
use laravel::testing::prelude::*;

#[laravel::test]
async fn sqlite_schema_matches_the_php_panel(_app: Application) -> laravel::Result<()> {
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
async fn migrations_are_recorded_under_the_php_names(_app: Application) -> laravel::Result<()> {
    let recorded = db::query!("SELECT migration FROM migrations")
        .select_as::<String>()
        .await?;

    let php_files = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/database/migrations"))?
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_suffix(".php"))
                .map(str::to_owned)
        });

    for name in php_files {
        assert!(
            recorded.contains(&name),
            "the PHP migration `{name}` has no Rust migration of the same name"
        );
    }

    Ok(())
}
