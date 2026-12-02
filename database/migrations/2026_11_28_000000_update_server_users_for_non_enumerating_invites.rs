use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_table("server_users").await? {
        return Ok(());
    }

    if !tx.schema().has_column("server_users", "email").await? {
        tx.schema()
            .alter("server_users", |table| {
                table.string("email").nullable().after("user_id");
            })
            .await?;

        tx.query(
            "UPDATE server_users SET email = LOWER(TRIM((SELECT u.email FROM users u WHERE u.id = server_users.user_id)))
             WHERE email IS NULL AND user_id IS NOT NULL",
        )
        .statement()
        .await?;

        tx.schema()
            .alter("server_users", |table| {
                table.string("email").change();
                table.unique(["server_id", "email"]);
            })
            .await?;
    }

    tx.schema()
        .alter("server_users", |table| {
            table.big_integer("user_id").unsigned().nullable().change();
        })
        .await
}
