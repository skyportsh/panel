//! The routes under `/api`: the daemon API skyportd calls and the public API (`/api/v1`).

use laravel::http::middleware::{LimitBody, LimitUploads};
use laravel::routing::Router;

use crate::http::handlers::api::{account, account_api_keys, client, client_server_files, client_servers, docs};
use crate::http::handlers::api::{
    application_activity, application_api_keys, application_locations, application_nodes, application_overview,
    application_settings, application_users,
};
use crate::http::handlers::api::{application_cargo, application_database_hosts, application_servers};
use crate::http::handlers::api::{
    client_server_activity, client_server_allocations, client_server_backups, client_server_databases,
    client_server_firewall, client_server_interconnects, client_server_settings, client_server_users,
    client_server_workflows,
};
use crate::http::handlers::daemon;
use crate::http::middleware::record_api_activity;
use crate::http::middleware::{
    AuthenticateApiKey, RequireApiPermission, api_security_headers, throttle_api_docs, throttle_daemon,
};

pub fn routes(route: &mut Router) {
    route.prefix("/daemon").middleware(throttle_daemon).group(|route| {
        route.post("/enroll", daemon::configuration::store);
        route.post("/heartbeat", daemon::heartbeat::store);
        route.post("/servers/{server}/runtime", daemon::server_runtime::store);
        route.get("/servers/{server}/sync", daemon::server_sync::show);
        route.post("/sftp/auth", daemon::sftp_auth::store);
        route.post("/activity", daemon::activity::store);
        route.post(
            "/servers/{server}/backups/{backup}/upload",
            daemon::backup_upload::store,
        );
    });

    route.prefix("/v1").middleware(api_security_headers).group(|route| {
        route.middleware(throttle_api_docs).group(|route| {
            route.get("/health", docs::health);
            route.get("/openapi.json", docs::schema);
        });

        route
            .prefix("/client")
            .middleware(AuthenticateApiKey::client())
            .middleware(record_api_activity)
            .group(|route| {
                route.get("/permissions", client::permissions);
                route
                    .get("/account", client::account)
                    .middleware(RequireApiPermission::any(&["account.read"]));
                route
                    .patch("/account", account::update)
                    .middleware(RequireApiPermission::any(&["account.update"]));
                route
                    .put("/account/password", account::update_password)
                    .middleware(RequireApiPermission::any(&["account.password"]));
                route
                    .get("/account/activity", account::activity)
                    .middleware(RequireApiPermission::any(&["account.activity.read"]));
                route
                    .get("/account/sessions", account::sessions)
                    .middleware(RequireApiPermission::any(&["account.sessions.read"]));
                route
                    .delete("/account/sessions/{session}", account::destroy_session)
                    .middleware(RequireApiPermission::any(&["account.sessions.delete"]));

                route
                    .get("/account/api-keys", account_api_keys::index)
                    .middleware(RequireApiPermission::any(&["account.api_keys.read"]));
                route
                    .post("/account/api-keys", account_api_keys::store)
                    .middleware(RequireApiPermission::any(&["account.api_keys.create"]));
                route
                    .get("/account/api-keys/{apiKey}", account_api_keys::show)
                    .middleware(RequireApiPermission::any(&["account.api_keys.read"]));
                route
                    .patch("/account/api-keys/{apiKey}", account_api_keys::update)
                    .middleware(RequireApiPermission::any(&["account.api_keys.update"]));
                route
                    .delete("/account/api-keys/{apiKey}", account_api_keys::destroy)
                    .middleware(RequireApiPermission::any(&["account.api_keys.delete"]));

                route
                    .get("/servers", client_servers::index)
                    .middleware(RequireApiPermission::any(&["server.read"]));
                route
                    .get("/servers/{server}", client_servers::show)
                    .middleware(RequireApiPermission::any(&["server.read"]));
                route
                    .get("/servers/{server}/websocket", client_servers::websocket)
                    .middleware(RequireApiPermission::any(&["control.console"]));
                route
                    .post("/servers/{server}/power", client_servers::power)
                    .middleware(RequireApiPermission::any(&[
                        "control.start",
                        "control.stop",
                        "control.restart",
                        "control.kill",
                        "control.reinstall",
                    ]));

                let files = "/servers/{server}/files";
                route
                    .get(&format!("{files}/list"), client_server_files::index)
                    .middleware(RequireApiPermission::any(&["file.read"]));
                route
                    .get(&format!("{files}/contents"), client_server_files::contents)
                    .middleware(RequireApiPermission::any(&["file.read"]));
                route
                    .put(&format!("{files}/contents"), client_server_files::update_contents)
                    .middleware(RequireApiPermission::any(&["file.update"]))
                    .middleware(LimitBody::megabytes(16));
                route
                    .post(&format!("{files}/create-file"), client_server_files::store_file)
                    .middleware(RequireApiPermission::any(&["file.create"]));
                route
                    .post(&format!("{files}/create-folder"), client_server_files::store_directory)
                    .middleware(RequireApiPermission::any(&["file.create"]));
                route
                    .delete(&format!("{files}/delete"), client_server_files::destroy)
                    .middleware(RequireApiPermission::any(&["file.delete"]));
                route
                    .patch(&format!("{files}/rename"), client_server_files::rename)
                    .middleware(RequireApiPermission::any(&["file.update"]));
                route
                    .post(&format!("{files}/move"), client_server_files::r#move)
                    .middleware(RequireApiPermission::any(&["file.update"]));
                route
                    .post(&format!("{files}/copy"), client_server_files::copy)
                    .middleware(RequireApiPermission::any(&["file.create"]));
                route
                    .patch(&format!("{files}/permissions"), client_server_files::update_permissions)
                    .middleware(RequireApiPermission::any(&["file.update"]));
                route
                    .post(&format!("{files}/archive"), client_server_files::archive)
                    .middleware(RequireApiPermission::any(&["file.create"]));
                route
                    .post(&format!("{files}/extract"), client_server_files::extract)
                    .middleware(RequireApiPermission::any(&["file.create"]));
                route
                    .post(&format!("{files}/pull"), client_server_files::pull)
                    .middleware(RequireApiPermission::any(&["file.create"]));
                route
                    .post(&format!("{files}/upload"), client_server_files::upload)
                    .middleware(RequireApiPermission::any(&["file.create"]))
                    .middleware(LimitUploads::megabytes(101));
                route
                    .get("/servers/{server}/backups", client_server_backups::index)
                    .middleware(RequireApiPermission::any(&["backup.read"]));
                route
                    .post("/servers/{server}/backups", client_server_backups::store)
                    .middleware(RequireApiPermission::any(&["backup.create"]));
                route
                    .get("/servers/{server}/backups/{backup}", client_server_backups::show)
                    .middleware(RequireApiPermission::any(&["backup.read"]));
                route
                    .get(
                        "/servers/{server}/backups/{backup}/download",
                        client_server_backups::download,
                    )
                    .middleware(RequireApiPermission::any(&["backup.download"]));
                route
                    .post(
                        "/servers/{server}/backups/{backup}/restore",
                        client_server_backups::restore,
                    )
                    .middleware(RequireApiPermission::any(&["backup.restore"]));
                route
                    .delete("/servers/{server}/backups/{backup}", client_server_backups::destroy)
                    .middleware(RequireApiPermission::any(&["backup.delete"]));
                route
                    .get("/servers/{server}/databases", client_server_databases::index)
                    .middleware(RequireApiPermission::any(&["database.read"]));
                route
                    .get("/servers/{server}/databases/hosts", client_server_databases::hosts)
                    .middleware(RequireApiPermission::any(&["database.read"]));
                route
                    .post("/servers/{server}/databases", client_server_databases::store)
                    .middleware(RequireApiPermission::any(&["database.create"]));
                route
                    .post(
                        "/servers/{server}/databases/{database}/rotate-password",
                        client_server_databases::rotate_password,
                    )
                    .middleware(RequireApiPermission::any(&["database.update"]));
                route
                    .delete(
                        "/servers/{server}/databases/{database}",
                        client_server_databases::destroy,
                    )
                    .middleware(RequireApiPermission::any(&["database.delete"]));
                route
                    .get(
                        "/servers/{server}/networking/allocations",
                        client_server_allocations::index,
                    )
                    .middleware(RequireApiPermission::any(&["allocation.read"]));
                route
                    .post(
                        "/servers/{server}/networking/allocations",
                        client_server_allocations::store,
                    )
                    .middleware(RequireApiPermission::any(&["allocation.create"]));
                route
                    .patch(
                        "/servers/{server}/networking/allocations/primary",
                        client_server_allocations::update_primary,
                    )
                    .middleware(RequireApiPermission::any(&["allocation.update"]));
                route
                    .delete(
                        "/servers/{server}/networking/allocations/{allocation}",
                        client_server_allocations::destroy,
                    )
                    .middleware(RequireApiPermission::any(&["allocation.delete"]));
                route
                    .get("/servers/{server}/networking/firewall", client_server_firewall::index)
                    .middleware(RequireApiPermission::any(&["firewall.read"]));
                route
                    .post("/servers/{server}/networking/firewall", client_server_firewall::store)
                    .middleware(RequireApiPermission::any(&["firewall.create"]));
                route
                    .delete(
                        "/servers/{server}/networking/firewall/{rule}",
                        client_server_firewall::destroy,
                    )
                    .middleware(RequireApiPermission::any(&["firewall.delete"]));
                route
                    .get(
                        "/servers/{server}/networking/interconnect",
                        client_server_interconnects::index,
                    )
                    .middleware(RequireApiPermission::any(&["interconnect.read", "settings.read"]));
                route
                    .post(
                        "/servers/{server}/networking/interconnect",
                        client_server_interconnects::store,
                    )
                    .middleware(RequireApiPermission::any(&["interconnect.create"]));
                route
                    .post(
                        "/servers/{server}/networking/interconnect/{interconnect}/join",
                        client_server_interconnects::join,
                    )
                    .middleware(RequireApiPermission::any(&["interconnect.update"]));
                route
                    .post(
                        "/servers/{server}/networking/interconnect/{interconnect}/leave",
                        client_server_interconnects::leave,
                    )
                    .middleware(RequireApiPermission::any(&["interconnect.update"]));
                route
                    .post(
                        "/servers/{server}/networking/interconnect/{interconnect}/add-server",
                        client_server_interconnects::add_server,
                    )
                    .middleware(RequireApiPermission::any(&["interconnect.update"]));
                route
                    .post(
                        "/servers/{server}/networking/interconnect/{interconnect}/remove-server",
                        client_server_interconnects::remove_server,
                    )
                    .middleware(RequireApiPermission::any(&["interconnect.update"]));
                route
                    .delete(
                        "/servers/{server}/networking/interconnect/{interconnect}",
                        client_server_interconnects::destroy,
                    )
                    .middleware(RequireApiPermission::any(&["interconnect.delete"]));
                route
                    .get("/servers/{server}/workflows", client_server_workflows::index)
                    .middleware(RequireApiPermission::any(&["workflow.read"]));
                route
                    .post("/servers/{server}/workflows", client_server_workflows::store)
                    .middleware(RequireApiPermission::any(&["workflow.create"]));
                route
                    .get("/servers/{server}/workflows/{workflow}", client_server_workflows::show)
                    .middleware(RequireApiPermission::any(&["workflow.read"]));
                route
                    .patch(
                        "/servers/{server}/workflows/{workflow}",
                        client_server_workflows::update,
                    )
                    .middleware(RequireApiPermission::any(&["workflow.update"]));
                route
                    .delete(
                        "/servers/{server}/workflows/{workflow}",
                        client_server_workflows::destroy,
                    )
                    .middleware(RequireApiPermission::any(&["workflow.delete"]));
                route
                    .get("/servers/{server}/users", client_server_users::index)
                    .middleware(RequireApiPermission::any(&["user.read"]));
                route
                    .post("/servers/{server}/users", client_server_users::store)
                    .middleware(RequireApiPermission::any(&["user.create"]));
                route
                    .patch("/servers/{server}/users/{serverUser}", client_server_users::update)
                    .middleware(RequireApiPermission::any(&["user.update"]));
                route
                    .delete("/servers/{server}/users/{serverUser}", client_server_users::destroy)
                    .middleware(RequireApiPermission::any(&["user.delete"]));
                route
                    .get("/servers/{server}/settings", client_server_settings::show)
                    .middleware(RequireApiPermission::any(&["settings.read"]));
                route
                    .patch(
                        "/servers/{server}/settings/general",
                        client_server_settings::update_general,
                    )
                    .middleware(RequireApiPermission::any(&["settings.rename"]));
                route
                    .patch(
                        "/servers/{server}/settings/startup",
                        client_server_settings::update_startup,
                    )
                    .middleware(RequireApiPermission::any(&["settings.startup"]));
                route
                    .get("/servers/{server}/activity", client_server_activity::index)
                    .middleware(RequireApiPermission::any(&["activity.read"]));
                route
                    .get("/servers/{server}/activity/export", client_server_activity::export)
                    .middleware(RequireApiPermission::any(&["activity.read"]));
            });

        // The Application API (`/api/v1/application/*`): admin keys, recorded like the Client API.
        route
            .prefix("/application")
            .middleware(AuthenticateApiKey::application())
            .middleware(record_api_activity)
            .group(|route| {
                route
                    .get("/overview", application_overview::show)
                    .middleware(RequireApiPermission::any(&["admin.overview.read"]));
                route.get("/permissions", application_overview::permissions);
                route
                    .get("/users", application_users::index)
                    .middleware(RequireApiPermission::any(&["admin.users.read"]));
                route
                    .post("/users", application_users::store)
                    .middleware(RequireApiPermission::any(&["admin.users.create"]));
                route
                    .delete("/users/bulk", application_users::bulk_destroy)
                    .middleware(RequireApiPermission::any(&["admin.users.delete"]));
                route
                    .get("/users/{user}", application_users::show)
                    .middleware(RequireApiPermission::any(&["admin.users.read"]));
                route
                    .patch("/users/{user}", application_users::update)
                    .middleware(RequireApiPermission::any(&["admin.users.update"]));
                route
                    .post("/users/{user}/suspend", application_users::suspend)
                    .middleware(RequireApiPermission::any(&["admin.users.suspend"]));
                route
                    .post("/users/{user}/unsuspend", application_users::unsuspend)
                    .middleware(RequireApiPermission::any(&["admin.users.suspend"]));
                route
                    .delete("/users/{user}", application_users::destroy)
                    .middleware(RequireApiPermission::any(&["admin.users.delete"]));
                route
                    .get("/locations", application_locations::index)
                    .middleware(RequireApiPermission::any(&["admin.locations.read"]));
                route
                    .post("/locations", application_locations::store)
                    .middleware(RequireApiPermission::any(&["admin.locations.create"]));
                route
                    .delete("/locations/bulk", application_locations::bulk_destroy)
                    .middleware(RequireApiPermission::any(&["admin.locations.delete"]));
                route
                    .get("/locations/{location}", application_locations::show)
                    .middleware(RequireApiPermission::any(&["admin.locations.read"]));
                route
                    .patch("/locations/{location}", application_locations::update)
                    .middleware(RequireApiPermission::any(&["admin.locations.update"]));
                route
                    .delete("/locations/{location}", application_locations::destroy)
                    .middleware(RequireApiPermission::any(&["admin.locations.delete"]));
                route
                    .get("/nodes", application_nodes::index)
                    .middleware(RequireApiPermission::any(&["admin.nodes.read"]));
                route
                    .post("/nodes", application_nodes::store)
                    .middleware(RequireApiPermission::any(&["admin.nodes.create"]));
                route
                    .delete("/nodes/bulk", application_nodes::bulk_destroy)
                    .middleware(RequireApiPermission::any(&["admin.nodes.delete"]));
                route
                    .get("/nodes/{node}", application_nodes::show)
                    .middleware(RequireApiPermission::any(&["admin.nodes.read"]));
                route
                    .patch("/nodes/{node}", application_nodes::update)
                    .middleware(RequireApiPermission::any(&["admin.nodes.update"]));
                route
                    .delete("/nodes/{node}", application_nodes::destroy)
                    .middleware(RequireApiPermission::any(&["admin.nodes.delete"]));
                route
                    .post(
                        "/nodes/{node}/configuration-token",
                        application_nodes::configuration_token,
                    )
                    .middleware(RequireApiPermission::any(&["admin.nodes.configure"]));
                route
                    .get("/nodes/{node}/allocations", application_nodes::allocations)
                    .middleware(RequireApiPermission::any(&["admin.allocations.read"]));
                route
                    .post("/nodes/{node}/allocations", application_nodes::store_allocations)
                    .middleware(RequireApiPermission::any(&["admin.allocations.create"]));
                route
                    .delete(
                        "/nodes/{node}/allocations/bulk",
                        application_nodes::bulk_destroy_allocations,
                    )
                    .middleware(RequireApiPermission::any(&["admin.allocations.delete"]));
                route
                    .delete(
                        "/nodes/{node}/allocations/{allocation}",
                        application_nodes::destroy_allocation,
                    )
                    .middleware(RequireApiPermission::any(&["admin.allocations.delete"]));
                route
                    .get("/cargo", application_cargo::index)
                    .middleware(RequireApiPermission::any(&["admin.cargo.read"]));
                route
                    .post("/cargo", application_cargo::store)
                    .middleware(RequireApiPermission::any(&["admin.cargo.create"]));
                route
                    .post("/cargo/import", application_cargo::import)
                    .middleware(RequireApiPermission::any(&["admin.cargo.import"]));
                route
                    .delete("/cargo/bulk", application_cargo::bulk_destroy)
                    .middleware(RequireApiPermission::any(&["admin.cargo.delete"]));
                route
                    .get("/cargo/{cargo}", application_cargo::show)
                    .middleware(RequireApiPermission::any(&["admin.cargo.read"]));
                route
                    .patch("/cargo/{cargo}", application_cargo::update)
                    .middleware(RequireApiPermission::any(&["admin.cargo.update"]));
                route
                    .delete("/cargo/{cargo}", application_cargo::destroy)
                    .middleware(RequireApiPermission::any(&["admin.cargo.delete"]));
                route
                    .get("/depot", application_cargo::depot_index)
                    .middleware(RequireApiPermission::any(&["admin.depot.read"]));
                route
                    .post("/depot/{key}/install", application_cargo::depot_install)
                    .middleware(RequireApiPermission::any(&["admin.depot.install"]));
                route
                    .delete("/depot/{key}", application_cargo::depot_destroy)
                    .middleware(RequireApiPermission::any(&["admin.depot.delete"]));
                route
                    .get("/servers", application_servers::index)
                    .middleware(RequireApiPermission::any(&["admin.servers.read"]));
                route
                    .post("/servers", application_servers::store)
                    .middleware(RequireApiPermission::any(&["admin.servers.create"]));
                route
                    .delete("/servers/bulk", application_servers::bulk_destroy)
                    .middleware(RequireApiPermission::any(&["admin.servers.delete"]));
                route
                    .get("/servers/{server}", application_servers::show)
                    .middleware(RequireApiPermission::any(&["admin.servers.read"]));
                route
                    .patch("/servers/{server}", application_servers::update)
                    .middleware(RequireApiPermission::any(&["admin.servers.update"]));
                route
                    .patch("/servers/{server}/startup", application_servers::update_startup)
                    .middleware(RequireApiPermission::any(&["admin.servers.startup"]));
                route
                    .get("/servers/{server}/allocations", application_servers::allocations)
                    .middleware(RequireApiPermission::any(&["admin.servers.read"]));
                route
                    .post("/servers/{server}/allocations", application_servers::store_allocation)
                    .middleware(RequireApiPermission::any(&["admin.servers.update"]));
                route
                    .patch(
                        "/servers/{server}/allocations/primary",
                        application_servers::update_primary_allocation,
                    )
                    .middleware(RequireApiPermission::any(&["admin.servers.update"]));
                route
                    .delete(
                        "/servers/{server}/allocations/{allocation}",
                        application_servers::destroy_allocation,
                    )
                    .middleware(RequireApiPermission::any(&["admin.servers.update"]));
                route
                    .post("/servers/{server}/reinstall", application_servers::reinstall)
                    .middleware(RequireApiPermission::any(&["admin.servers.reinstall"]));
                route
                    .post("/servers/{server}/suspend", application_servers::suspend)
                    .middleware(RequireApiPermission::any(&["admin.servers.suspend"]));
                route
                    .post("/servers/{server}/unsuspend", application_servers::unsuspend)
                    .middleware(RequireApiPermission::any(&["admin.servers.unsuspend"]));
                route
                    .get("/servers/{server}/install-log", application_servers::install_log)
                    .middleware(RequireApiPermission::any(&["admin.servers.install_log"]));
                route
                    .post("/servers/{server}/transfer", application_servers::transfer)
                    .middleware(RequireApiPermission::any(&["admin.servers.transfer"]));
                route
                    .post(
                        "/servers/{server}/transfer/cancel",
                        application_servers::cancel_transfer,
                    )
                    .middleware(RequireApiPermission::any(&["admin.servers.transfer"]));
                route
                    .delete("/servers/{server}", application_servers::destroy)
                    .middleware(RequireApiPermission::any(&["admin.servers.delete"]));
                route
                    .get("/database-hosts", application_database_hosts::index)
                    .middleware(RequireApiPermission::any(&["admin.database_hosts.read"]));
                route
                    .post("/database-hosts", application_database_hosts::store)
                    .middleware(RequireApiPermission::any(&["admin.database_hosts.create"]));
                route
                    .delete("/database-hosts/bulk", application_database_hosts::bulk_destroy)
                    .middleware(RequireApiPermission::any(&["admin.database_hosts.delete"]));
                route
                    .get("/database-hosts/{databaseHost}", application_database_hosts::show)
                    .middleware(RequireApiPermission::any(&["admin.database_hosts.read"]));
                route
                    .patch("/database-hosts/{databaseHost}", application_database_hosts::update)
                    .middleware(RequireApiPermission::any(&["admin.database_hosts.update"]));
                route
                    .post(
                        "/database-hosts/{databaseHost}/test",
                        application_database_hosts::test_connection,
                    )
                    .middleware(RequireApiPermission::any(&["admin.database_hosts.test"]));
                route
                    .delete("/database-hosts/{databaseHost}", application_database_hosts::destroy)
                    .middleware(RequireApiPermission::any(&["admin.database_hosts.delete"]));
                route
                    .get("/activity", application_activity::index)
                    .middleware(RequireApiPermission::any(&["admin.activity.read"]));
                route
                    .get("/settings", application_settings::show)
                    .middleware(RequireApiPermission::any(&["admin.settings.read"]));
                route
                    .patch("/settings", application_settings::update)
                    .middleware(RequireApiPermission::any(&["admin.settings.update"]));
                route
                    .get("/api-keys", application_api_keys::index)
                    .middleware(RequireApiPermission::any(&["admin.api_keys.read"]));
                route
                    .post("/api-keys", application_api_keys::store)
                    .middleware(RequireApiPermission::any(&["admin.api_keys.create"]));
                route
                    .delete("/api-keys/bulk", application_api_keys::bulk_destroy)
                    .middleware(RequireApiPermission::any(&["admin.api_keys.delete"]));
                route
                    .get("/api-keys/{apiKey}", application_api_keys::show)
                    .middleware(RequireApiPermission::any(&["admin.api_keys.read"]));
                route
                    .patch("/api-keys/{apiKey}", application_api_keys::update)
                    .middleware(RequireApiPermission::any(&["admin.api_keys.update"]));
                route
                    .delete("/api-keys/{apiKey}", application_api_keys::destroy)
                    .middleware(RequireApiPermission::any(&["admin.api_keys.delete"]));
            });
    });
}
