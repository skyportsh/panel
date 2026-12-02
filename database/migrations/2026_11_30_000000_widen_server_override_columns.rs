use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("servers", |table| {
            table.text("startup_command_override").nullable().change();
            table.string("docker_image_override").length(500).nullable().change();
        })
        .await
}
