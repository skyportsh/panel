//! Application services: the logic behind handlers, kept out of HTTP types so it is easy to test.
//! Mirrors `app/Services` of the PHP panel; each area adds its services here.

pub mod api_key_authentication;
pub mod api_keys;
pub mod api_permission_registry;
pub mod app_settings;
pub mod node_configuration;
pub mod node_heartbeat;
pub mod openapi_specification;
pub mod panel_version;
pub mod password_resets;
pub mod server_configuration;
pub mod server_power;
pub mod server_runtime_update;
pub mod server_subusers;
pub mod server_transfer;
pub mod two_factor;
pub mod user_deletion;
pub mod user_sessions;
