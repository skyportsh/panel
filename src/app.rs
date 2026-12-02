use laravel::foundation::ApplicationBuilder;
use laravel::{Application, inertia, model};

use laravel::config::cache::StoreConfig;

use crate::drivers::{PhpCacheStore, PhpSessionStore};
use crate::http::middleware::HandleInertiaRequests;
use crate::models::User;
use crate::routes;

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(laravel::db::migrations!("database/migrations"))
        .with_schema(laravel::db::schema!("database/schema"))
        .with_services(|app| {
            register_drivers(app);
        })
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
        })
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .api(routes::api::routes)
                .channels(routes::channels::routes)
                .health("/up");
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(inertia::middleware(HandleInertiaRequests));
            });
        })
}

/// Replaces the framework's `database` session and cache drivers with ones over the PHP panel's
/// tables (see `crate::drivers`).
fn register_drivers(app: &mut laravel::container::Registrar) {
    app.sessions().extend("database", |app| async move {
        let config = &app.config().session;
        Ok(PhpSessionStore::new(config.connection.clone(), config.table.clone()))
    });

    app.cache().extend("database", async |_app, definition| match definition.config() {
        StoreConfig::Database(config) => Ok(PhpCacheStore::new(
            config.connection.clone(),
            config.table.clone(),
            config.lock_table.clone(),
        )),
        _ => Ok(PhpCacheStore::new(None, "cache", "cache_locks")),
    });
}

pub fn create() -> Application {
    configure().create()
}
