use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let indexes: [(&str, &[&str], &str); 8] = [
        ("servers", &["user_id", "status"], "servers_user_status_idx"),
        ("servers", &["node_id", "status"], "servers_node_status_idx"),
        ("servers", &["updated_at"], "servers_updated_at_idx"),
        ("allocations", &["node_id", "server_id", "port"], "allocations_node_server_port_idx"),
        ("user_activities", &["created_at"], "user_activities_created_at_idx"),
        ("user_activities", &["route_name", "created_at"], "user_activities_route_created_idx"),
        ("backups", &["server_id", "created_at"], "backups_server_created_idx"),
        ("server_users", &["user_id", "server_id"], "server_users_user_server_idx"),
    ];

    for (table_name, columns, index_name) in indexes {
        if !tx.schema().has_table(table_name).await? || tx.schema().has_index(table_name, index_name).await? {
            continue;
        }
        let columns: Vec<String> = columns.iter().map(|column| (*column).to_owned()).collect();
        tx.schema()
            .alter(table_name, |table| {
                table.index(columns).name(index_name);
            })
            .await?;
    }

    Ok(())
}
