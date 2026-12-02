//! (B) The client server pages under `/server/{server}` and their JSON endpoints under
//! `/api/client/servers/{server}`, registered inside the `auth` + `client-mutations` group of
//! `web.rs`, with the extra limiters PHP puts on single routes.

use laravel::routing::Router;

use crate::http::handlers::client::{self, console};
use crate::http::middleware::{ClientLimiter, throttle_client};

pub fn routes(route: &mut Router) {
    route.middleware(client::redirect_missing_server).group(|route| {
        route.get("/server/{server}/console", console::show);

        route
            .post("/api/client/servers/{server}/power", console::power)
            .middleware(throttle_client(ClientLimiter::Power));
        route.get("/api/client/servers/{server}/websocket", console::websocket);
        route.get("/api/client/servers/{server}/transfer", console::transfer);
    });
}
