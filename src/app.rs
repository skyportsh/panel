use laravel::foundation::ApplicationBuilder;
use laravel::{Application, inertia, model};

use laravel::config::cache::StoreConfig;

use crate::drivers::{PhpCacheStore, PhpSessionStore};
use laravel::cookie::EncryptCookies;
use laravel::http::middleware::TrimStrings;
use laravel::validation::PasswordRule;

use crate::config::Skyport;
use crate::http::middleware::{
    HandleInertiaRequests, apply_app_settings, ensure_user_is_not_suspended, handle_appearance, record_user_activity,
    secure_headers,
};
use crate::models::User;
use crate::routes;
use crate::services::database_provisioner::{DatabaseProvisioner, MysqlProvisioner};

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(laravel::db::migrations!("database/migrations"))
        .with_schema(laravel::db::schema!("database/schema"))
        .with_services(|app| {
            register_drivers(app);
            // The PHP panel's `Password::defaults()`. It also requires uncompromised passwords in
            // production, which has no Rust equivalent yet (see docs/rust-port.md).
            app.instance(PasswordRule::min(12).mixed_case().letters().numbers().symbols());
            app.instance_as::<dyn DatabaseProvisioner>(std::sync::Arc::new(MysqlProvisioner));
        })
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
        })
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .web(routes::api_docs::routes)
                .api(routes::api::routes)
                .channels(routes::channels::routes)
                .health("/up");
        })
        .with_middleware(|middleware, config| {
            let proxies = config.section::<Skyport>().trusted_proxies();
            if !proxies.is_empty() {
                middleware.trust_proxies(proxies);
            }
            // The front end writes these cookies itself.
            middleware.replace(EncryptCookies::except(["appearance", "sidebar_state"]));
            // File contents are saved exactly as typed.
            middleware.replace(TrimStrings::except(["contents"]));

            middleware.web(|web| {
                web.append(apply_app_settings);
                web.append(handle_appearance);
                web.append(ensure_user_is_not_suspended);
                web.append(record_user_activity);
                web.append(secure_headers);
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

    app.cache()
        .extend("database", async |_app, definition| match definition.config() {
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
