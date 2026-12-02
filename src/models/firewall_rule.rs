//! The `firewall_rules` table.

use laravel::time::Timestamp;
use laravel::model::{BelongsTo, create, factory, Faker, IntoCreate, model};

use crate::models::Server;


#[model(table = "firewall_rules")]
pub struct FirewallRule {
    pub id: i64,
    pub server_id: i64,
    pub action: String,
    pub direction: String,
    pub notes: Option<String>,
    pub port_end: Option<i64>,
    pub port_start: Option<i64>,
    pub protocol: String,
    #[default]
    pub source: String,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub server: BelongsTo<Server>,
}

#[factory(FirewallRule)]
pub struct FirewallRuleFactory;

impl FirewallRuleFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<FirewallRule> {
        let port = fake.number(1024_i64..=65535);
        create!(FirewallRule {
            server: Server::factory(),
            direction: *fake.pick(&["inbound", "outbound"]),
            action: *fake.pick(&["allow", "deny"]),
            protocol: *fake.pick(&["tcp", "udp"]),
            source: "0.0.0.0/0",
            port_start: port,
            port_end: port,
        })
    }
}
