use laravel::config::Env;
use laravel::foundation::ApplicationBuilder;
use laravel::{Application, inertia, model};

use laravel::config::cache::StoreConfig;

use crate::drivers::{PhpCacheStore, PhpDatabaseQueue, PhpSessionStore};
use laravel::cookie::EncryptCookies;
use laravel::http::middleware::TrimStrings;
use laravel::validation::PasswordRule;

use crate::config::Skyport;
use crate::config::php_env::PhpEnv;
use crate::http::middleware::{
    HandleInertiaRequests, apply_app_settings, ensure_user_is_not_suspended, handle_appearance, record_user_activity,
    require_two_factor, secure_headers,
};
use crate::models::User;
use crate::routes;
use crate::services::database_provisioner::{DatabaseProvisioner, MysqlProvisioner};

/// The application, reading the process's environment and `.env`.
pub fn configure() -> ApplicationBuilder {
    configure_with_env(Env::from_process())
}

/// The application, reading `env`, with the PHP panel's values that the framework names
/// differently translated first (`config::php_env`).
pub fn configure_with_env(env: Env) -> ApplicationBuilder {
    let php = PhpEnv::read(&env);
    php.apply(builder().replace_env(env))
}

fn builder() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(laravel::db::migrations!("database/migrations"))
        .with_schema(laravel::db::schema!("database/schema"))
        .with_services(|app| {
            register_drivers(app);
            // The PHP panel's `Password::defaults()`. It also requires uncompromised passwords in
            // production, which has no Rust equivalent yet (see docs/architecture.md).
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
            middleware.replace(EncryptCookies::except([
                "appearance",
                "sidebar_state",
                "home_server_scope",
                "home_server_sort",
                "admin_server_sort",
            ]));
            // File contents are saved exactly as typed.
            middleware.replace(TrimStrings::except(["contents"]));

            middleware.web(|web| {
                web.append(apply_app_settings);
                web.append(handle_appearance);
                web.append(ensure_user_is_not_suspended);
                web.append(require_two_factor);
                web.append(record_user_activity);
                web.append(secure_headers);
                web.append(inertia::middleware(HandleInertiaRequests));
            });
        })
}

/// Replaces the framework's `database` session, cache, and queue drivers with ones over the PHP
/// panel's tables, and adds the PHP panel's mail transports (see `crate::drivers`).
fn register_drivers(app: &mut laravel::container::Registrar) {
    crate::drivers::mail::register(app);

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

    app.queue()
        .extend("database", async |_app, definition| match definition.config() {
            laravel::config::queue::ConnectionConfig::Database(config) => Ok(PhpDatabaseQueue::new(
                definition.name().to_owned(),
                config.connection.clone(),
                config.table.clone(),
            )),
            _ => Ok(PhpDatabaseQueue::new(definition.name().to_owned(), None, "jobs")),
        });
}

pub fn create() -> Application {
    configure().create()
}
