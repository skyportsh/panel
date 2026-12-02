//! Application services: the logic behind handlers, kept out of HTTP types so it is easy to test.
//! Mirrors `app/Services` of the PHP panel; each area adds its services here.

pub mod api_keys;
pub mod app_settings;
pub mod database_provisioner;
pub mod password_resets;
pub mod server_access;
pub mod server_allocations;
pub mod server_backups;
pub mod server_configuration;
pub mod server_databases;
pub mod server_interconnects;
pub mod server_power;
pub mod server_subusers;
pub mod two_factor;
pub mod user_deletion;
pub mod user_sessions;
