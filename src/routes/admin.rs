//! The admin routes under `/admin` (the PHP panel's `routes/admin.php`): signed-in admins only,
//! except `/admin/stop-impersonating`, which the impersonated user calls.

use laravel::auth::Authenticate;
use laravel::routing::Router;

use crate::http::handlers::admin::server_transfers;
use crate::http::handlers::admin::{
    activity, api_keys, cargo, cargo_bays, dashboard, database_hosts, depot, locations, mounts, nodes, servers,
    settings, users,
};
use crate::http::middleware::ensure_admin;

pub fn routes(route: &mut Router) {
    route.middleware(Authenticate).middleware(ensure_admin).group(|route| {
        route.get("/admin", dashboard::index);

        route.get("/admin/users", users::index);
        route.post("/admin/users", users::store);
        route.delete("/admin/users/bulk-destroy", users::bulk_destroy);
        route.get("/admin/users/{user}", users::show);
        route.patch("/admin/users/{user}", users::update);
        route.put("/admin/users/{user}/password", users::update_password);
        route.put("/admin/users/{user}/role", users::update_role);
        route.delete("/admin/users/{user}/two-factor", users::reset_two_factor);
        route.delete("/admin/users/{user}", users::destroy);
        route.post("/admin/users/{user}/suspend", users::suspend);
        route.post("/admin/users/{user}/unsuspend", users::unsuspend);
        route.post("/admin/users/{user}/impersonate", users::impersonate);

        route.get("/admin/locations", locations::index);
        route.post("/admin/locations", locations::store);
        route.delete("/admin/locations/bulk-destroy", locations::bulk_destroy);
        route.get("/admin/locations/{location}", locations::show);
        route.patch("/admin/locations/{location}", locations::update);
        route.delete("/admin/locations/{location}", locations::destroy);

        route.get("/admin/cargo", cargo::index);
        route.post("/admin/cargo", cargo::store);
        route.post("/admin/cargo/import", cargo::import);
        route.get("/admin/cargo/{cargo}", cargo::show);
        route.put("/admin/cargo/{cargo}/bay", cargo::assign_bay);
        route.patch("/admin/cargo/{cargo}", cargo::update);
        route.delete("/admin/cargo/bulk-destroy", cargo::bulk_destroy);
        route.delete("/admin/cargo/{cargo}", cargo::destroy);
        route.get("/admin/cargo-bays", cargo_bays::index);
        route.post("/admin/cargo-bays", cargo_bays::store);
        route.get("/admin/cargo-bays/{cargo_bay}", cargo_bays::show);
        route.patch("/admin/cargo-bays/{cargo_bay}", cargo_bays::update);
        route.delete("/admin/cargo-bays/{cargo_bay}", cargo_bays::destroy);
        route.get("/admin/depot", depot::index);
        route.post("/admin/depot/refresh", depot::refresh);
        route.patch("/admin/depot/settings", depot::update_settings);
        route.post("/admin/depot/update-all", depot::update_all);
        route.post("/admin/depot/cargo/{cargo}/update", depot::update);
        route.post("/admin/depot/{key}/install", depot::install);
        route.delete("/admin/depot/{key}", depot::destroy);

        route.get("/admin/databases", database_hosts::index);
        route.post("/admin/databases", database_hosts::store);
        route.post("/admin/databases/{databaseHost}/test", database_hosts::test_connection);
        route.patch("/admin/databases/{databaseHost}", database_hosts::update);
        route.delete("/admin/databases/bulk-destroy", database_hosts::bulk_destroy);
        route.delete("/admin/databases/{databaseHost}", database_hosts::destroy);

        route.get("/admin/nodes", nodes::index);
        route.post("/admin/nodes", nodes::store);
        route.post("/admin/nodes/{node}/configure-token", nodes::configure_token);
        route.post("/admin/nodes/{node}/allocations", nodes::store_allocations);
        route.delete(
            "/admin/nodes/{node}/allocations/bulk-destroy",
            nodes::bulk_destroy_allocations,
        );
        route.delete(
            "/admin/nodes/{node}/allocations/{allocation}",
            nodes::destroy_allocation,
        );
        route.get("/admin/nodes/{node}", nodes::show);
        route.patch("/admin/nodes/{node}", nodes::update);
        route.delete("/admin/nodes/bulk-destroy", nodes::bulk_destroy);
        route.delete("/admin/nodes/{node}", nodes::destroy);

        route.get("/admin/servers", servers::index);
        route.get("/admin/servers/{server}/install-log", servers::install_log);
        route.post("/admin/servers/{server}/reinstall", servers::reinstall);
        route.get("/admin/servers/{server}", servers::show);
        route.post("/admin/servers/{server}/suspend", servers::suspend);
        route.post("/admin/servers/{server}/unsuspend", servers::unsuspend);
        route.post("/admin/servers", servers::store);
        route.patch("/admin/servers/{server}", servers::update);
        route.patch("/admin/servers/{server}/startup", servers::update_startup);
        route.post("/admin/servers/{server}/allocations", servers::store_allocation);
        route.patch(
            "/admin/servers/{server}/allocations/primary",
            servers::update_primary_allocation,
        );
        route.delete(
            "/admin/servers/{server}/allocations/{allocation}",
            servers::destroy_allocation,
        );
        route.post("/admin/servers/{server}/mounts", mounts::attach);
        route.delete("/admin/servers/{server}/mounts/{mount}", mounts::detach);
        route.get("/admin/servers/{server}/transfer", servers::show_transfer);
        route.post("/admin/servers/{server}/transfer", server_transfers::transfer);
        route.post(
            "/admin/servers/{server}/transfer/cancel",
            server_transfers::cancel_transfer,
        );
        route.delete("/admin/servers/bulk-destroy", servers::bulk_destroy);
        route.delete("/admin/servers/{server}", servers::destroy);

        route.get("/admin/mounts", mounts::index);
        route.post("/admin/mounts", mounts::store);
        route.get("/admin/mounts/{mount}", mounts::show);
        route.patch("/admin/mounts/{mount}", mounts::update);
        route.delete("/admin/mounts/{mount}", mounts::destroy);

        route.get("/admin/activity", activity::index);

        route.get("/admin/api-keys", api_keys::index);
        route.post("/admin/api-keys", api_keys::store);
        route.delete("/admin/api-keys/bulk-destroy", api_keys::bulk_destroy);
        route.patch("/admin/api-keys/{apiKey}", api_keys::update);
        route.delete("/admin/api-keys/{apiKey}", api_keys::destroy);

        route.get("/admin/settings", settings::index);
        route.patch("/admin/settings", settings::update);
        route.post("/admin/settings/mail/test", settings::send_test_mail);
        route.patch("/admin/settings/backups", settings::update_backups);
        route.post("/admin/settings/backups/test", settings::test_backups);
    });

    route.middleware(Authenticate).group(|route| {
        route.post("/admin/stop-impersonating", users::stop_impersonating);
    });
}
