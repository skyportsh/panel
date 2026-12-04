//! Application services: the logic behind handlers, kept out of HTTP types so it is easy to test.
//! Mirrors `app/Services` of the PHP panel; each area adds its services here.

pub mod api_key_authentication;
pub mod api_key_management;
pub mod api_keys;
pub mod api_permission_registry;
pub mod app_settings;
pub mod cargo_bays;
pub mod cargo_definitions;
pub mod database_provisioner;
pub mod depot;
pub mod node_allocation;
pub mod node_capacity;
pub mod node_configuration;
pub mod node_heartbeat;
pub mod openapi_specification;
pub mod panel_version;
pub mod passkeys;
pub mod password_resets;
pub mod server_access;
pub mod server_allocations;
pub mod server_backups;
pub mod server_configuration;
pub mod server_databases;
pub mod server_events;
pub mod server_firewall;
pub mod server_interconnects;
pub mod server_management;
pub mod server_power;
pub mod server_runtime_update;
pub mod server_subusers;
pub mod server_transfer;
pub mod server_variables;
pub mod server_workflows;
pub mod two_factor;
pub mod user_deletion;
pub mod user_sessions;
