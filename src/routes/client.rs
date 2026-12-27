//! (B) The client server pages under `/server/{server}` and their JSON endpoints under
//! `/api/client/servers/{server}`, registered inside the `auth` + `client-mutations` group of
//! `web.rs`, with the extra limiters PHP puts on single routes.

use laravel::http::middleware::{LimitBody, LimitUploads};
use laravel::routing::Router;

use crate::http::handlers::client::{
    self, activity, allocations, backups, console, databases, files, firewall, interconnect, settings, users, workflows,
};
use crate::http::middleware::{ClientLimiter, throttle_client};

pub fn routes(route: &mut Router) {
    route.middleware(client::redirect_missing_server).group(|route| {
        route.get("/server/{server}/console", console::show);
        route.get("/server/{server}/activity", activity::index);
        route.get("/server/{server}/activity/export", activity::export);
        route.get("/server/{server}/files", files::show);
        let networking = "/server/{server}/networking/allocations";
        route.get(networking, allocations::index);
        route
            .post(networking, allocations::store)
            .middleware(throttle_client(ClientLimiter::Allocations));
        route.patch(&format!("{networking}/primary"), allocations::update_primary);
        route
            .delete(&format!("{networking}/{{allocation}}"), allocations::destroy)
            .middleware(throttle_client(ClientLimiter::Allocations));
        route.get("/server/{server}/networking/firewall", firewall::index);
        route.post("/server/{server}/networking/firewall", firewall::store);
        route.delete("/server/{server}/networking/firewall/{rule}", firewall::destroy);
        let interconnects = "/server/{server}/networking/interconnect";
        route.get(interconnects, interconnect::index);
        route.post(interconnects, interconnect::store);
        route.post(&format!("{interconnects}/{{interconnect}}/join"), interconnect::join);
        route.post(&format!("{interconnects}/{{interconnect}}/leave"), interconnect::leave);
        route.post(
            &format!("{interconnects}/{{interconnect}}/add-server"),
            interconnect::add_server,
        );
        route.post(
            &format!("{interconnects}/{{interconnect}}/remove-server"),
            interconnect::remove_server,
        );
        route.delete(&format!("{interconnects}/{{interconnect}}"), interconnect::destroy);
        let backup_pages = "/server/{server}/backups";
        route.get(backup_pages, backups::index);
        route.post(backup_pages, backups::store);
        route.post(&format!("{backup_pages}/{{backup}}/restore"), backups::restore);
        route.get(&format!("{backup_pages}/{{backup}}/download"), backups::download);
        route.delete(&format!("{backup_pages}/{{backup}}"), backups::destroy);
        let database_pages = "/server/{server}/databases";
        route.get(database_pages, databases::index);
        route
            .post(database_pages, databases::store)
            .middleware(throttle_client(ClientLimiter::Databases));
        route.post(
            &format!("{database_pages}/{{database}}/rotate-password"),
            databases::rotate_password,
        );
        route
            .delete(&format!("{database_pages}/{{database}}"), databases::destroy)
            .middleware(throttle_client(ClientLimiter::Databases));
        route.get("/server/{server}/settings", settings::show);
        route.patch("/server/{server}/settings/general", settings::update_general);
        route.patch("/server/{server}/settings/startup", settings::update_startup);
        let user_pages = "/server/{server}/users";
        route.get(user_pages, users::index);
        route.post(user_pages, users::store);
        route.patch(&format!("{user_pages}/{{serverUser}}"), users::update);
        route.delete(&format!("{user_pages}/{{serverUser}}"), users::destroy);
        route.get("/server/{server}/workflows", workflows::index);
        route.post("/server/{server}/workflows", workflows::store);
        route.patch("/server/{server}/workflows/{workflow}", workflows::update);
        route.delete("/server/{server}/workflows/{workflow}", workflows::destroy);

        route
            .post("/api/client/servers/{server}/power", console::power)
            .middleware(throttle_client(ClientLimiter::Power));
        route.get("/api/client/servers/{server}/websocket", console::websocket);
        route.get("/api/client/servers/{server}/transfer", console::transfer);

        let api = "/api/client/servers/{server}/files";
        route.get(&format!("{api}/contents"), files::contents);
        route.get(&format!("{api}/download"), files::download);
        route
            .put(&format!("{api}/contents"), files::update_contents)
            .middleware(LimitBody::megabytes(16));
        route.post(api, files::store_file);
        route.post(&format!("{api}/directories"), files::store_directory);
        route.delete(api, files::destroy);
        route.patch(&format!("{api}/rename"), files::rename);
        route.post(&format!("{api}/move"), files::r#move);
        route.post(&format!("{api}/copy"), files::copy);
        route.patch(&format!("{api}/permissions"), files::update_permissions);
        route
            .post(&format!("{api}/archive"), files::archive)
            .middleware(throttle_client(ClientLimiter::Archives));
        route
            .post(&format!("{api}/extract"), files::extract)
            .middleware(throttle_client(ClientLimiter::Archives));
        route
            .post(&format!("{api}/pull"), files::pull)
            .middleware(throttle_client(ClientLimiter::Archives));
        route
            .post(&format!("{api}/upload"), files::upload)
            .middleware(throttle_client(ClientLimiter::Uploads))
            .middleware(LimitUploads::megabytes(101));
    });
}
