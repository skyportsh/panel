//! One model per table of the PHP panel's schema, each with its factory below it.
//!
//! Field names and types follow the columns exactly (see `tests/schema_test.rs`). Secrets are
//! `#[serde(skip)]` (PHP `$hidden`), and PHP's `encrypted` casts are `Encrypted<String>`, which
//! reads and writes the same payload as Laravel's `Crypt::encryptString`.

mod allocation;
mod api_key;
mod app_setting;
mod backup;
mod cargo;
mod cargo_bay;
mod database_host;
mod depot_snapshot;
mod depot_update;
mod firewall_rule;
mod interconnect;
mod location;
mod mount;
mod node;
mod node_credential;
mod passkey;
mod server;
mod server_activity;
mod server_database;
mod server_event;
mod server_transfer;
mod server_user;
mod user;
mod user_activity;
mod user_ssh_key;
mod workflow;

pub use allocation::{Allocation, AllocationFactory};
pub use api_key::{ApiKey, ApiKeyFactory};
pub use app_setting::{AppSetting, AppSettingFactory};
pub use backup::{Backup, BackupFactory};
pub use cargo::{Cargo, CargoFactory};
pub use cargo_bay::{CargoBay, CargoBayFactory};
pub use database_host::{DatabaseHost, DatabaseHostFactory};
pub use depot_snapshot::{DepotSnapshot, DepotSnapshotFactory};
pub use depot_update::{DepotUpdate, DepotUpdateFactory};
pub use firewall_rule::{FirewallRule, FirewallRuleFactory};
pub use interconnect::{Interconnect, InterconnectFactory};
pub use location::{Location, LocationFactory};
pub use mount::{Mount, MountFactory};
pub use node::{Node, NodeFactory};
pub use node_credential::{NodeCredential, NodeCredentialFactory};
pub use passkey::{Passkey, PasskeyFactory};
pub use server::{Server, ServerFactory};
pub use server_activity::{ServerActivity, ServerActivityFactory};
pub use server_database::{ServerDatabase, ServerDatabaseFactory};
pub use server_event::{ServerEvent, ServerEventFactory};
pub use server_transfer::{ServerTransfer, ServerTransferFactory};
pub use server_user::{ServerUser, ServerUserFactory};
pub use user::{User, UserFactory};
pub use user_activity::{UserActivity, UserActivityFactory};
pub use user_ssh_key::{UserSshKey, UserSshKeyFactory};
pub use workflow::{Workflow, WorkflowFactory};
