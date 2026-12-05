use laravel::db::AnyTransaction;

/// When the account last lost its administrator rights. A former administrator's email address
/// and password stay protected like an administrator's, so taking someone's admin rights away
/// can't be the first step of taking over their account.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_column("users", "admin_revoked_at").await? {
        return Ok(());
    }

    tx.schema()
        .alter("users", |table| {
            table.timestamp("admin_revoked_at").nullable();
        })
        .await
}
