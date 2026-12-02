//! The admin routes under `/admin` (the PHP panel's `routes/admin.php`): signed-in admins only,
//! except `/admin/stop-impersonating`, which the impersonated user calls.

use laravel::auth::Authenticate;
use laravel::routing::Router;

use crate::http::handlers::admin::{activity, dashboard, locations, settings, users};
use crate::http::middleware::ensure_admin;

pub fn routes(route: &mut Router) {
    route.middleware(Authenticate).middleware(ensure_admin).group(|route| {
        route.get("/admin", dashboard::index);

        route.get("/admin/users", users::index);
        route.post("/admin/users", users::store);
        route.delete("/admin/users/bulk-destroy", users::bulk_destroy);
        route.patch("/admin/users/{user}", users::update);
        route.delete("/admin/users/{user}", users::destroy);
        route.post("/admin/users/{user}/suspend", users::suspend);
        route.post("/admin/users/{user}/unsuspend", users::unsuspend);
        route.post("/admin/users/{user}/impersonate", users::impersonate);

        route.get("/admin/locations", locations::index);
        route.post("/admin/locations", locations::store);
        route.delete("/admin/locations/bulk-destroy", locations::bulk_destroy);
        route.patch("/admin/locations/{location}", locations::update);
        route.delete("/admin/locations/{location}", locations::destroy);

        route.get("/admin/activity", activity::index);

        route.get("/admin/settings", settings::index);
        route.patch("/admin/settings", settings::update);
    });

    route.middleware(Authenticate).group(|route| {
        route.post("/admin/stop-impersonating", users::stop_impersonating);
    });
}
