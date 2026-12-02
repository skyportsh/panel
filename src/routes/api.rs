//! The `api` routes (prefixed with `/api`): the daemon API skyportd calls, mirroring
//! `routes/api.php`, and the public API under `/api/v1` (`routes/api_v1.php`).

use laravel::prelude::*;

use crate::http::handlers::daemon;
use crate::http::middleware::throttle_daemon;

pub fn routes(route: &mut Router) {
    route.prefix("/daemon").middleware(throttle_daemon).group(|route| {
        route.post("/enroll", daemon::configuration::store);
        route.post("/heartbeat", daemon::heartbeat::store);
        route.post("/servers/{server}/runtime", daemon::server_runtime::store);
        route.get("/servers/{server}/sync", daemon::server_sync::show);
        route.post("/sftp/auth", daemon::sftp_auth::store);
    });
}
