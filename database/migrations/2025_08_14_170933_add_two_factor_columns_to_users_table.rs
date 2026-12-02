use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("users", |table| {
            table.text("two_factor_secret").after("password").nullable();
            table.text("two_factor_recovery_codes").after("two_factor_secret").nullable();
            table.timestamp("two_factor_confirmed_at").after("two_factor_recovery_codes").nullable();
        })
        .await
}
