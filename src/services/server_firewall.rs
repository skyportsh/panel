//! A server's firewall rules. The PHP panel keeps this logic in its firewall controllers: a rule is
//! stored or deleted, then the server's configuration (which carries the rules) is pushed to
//! skyportd through `ServerRemoteUpdateService::push` ([`crate::daemon::server::push`]).

use laravel::model::create;

use crate::daemon;
use crate::models::{FirewallRule, Server};

/// A validated rule (`StoreFirewallRuleRequest`).
pub struct NewRule {
    pub direction: String,
    pub action: String,
    pub protocol: String,
    pub source: String,
    pub port_start: Option<i64>,
    pub port_end: Option<i64>,
    pub notes: Option<String>,
}

/// Pushes the server's current configuration; whether skyportd accepted it.
async fn push(server: &Server) -> laravel::Result<bool> {
    let fresh = Server::find(server.id).await?.unwrap_or_else(|| server.clone());

    daemon::server::push(&fresh, None).await
}

/// Stores a rule for the server and pushes it. Returns the rule and whether skyportd took it.
pub async fn create(server: &Server, rule: NewRule) -> laravel::Result<(FirewallRule, bool)> {
    let rule = create!(FirewallRule {
        server_id: server.id,
        direction: rule.direction,
        action: rule.action,
        protocol: rule.protocol,
        source: rule.source,
        port_start: rule.port_start,
        port_end: rule.port_end,
        notes: rule.notes,
    })
    .await?;
    let synced = push(server).await?;

    Ok((rule, synced))
}

/// Deletes one of the server's rules and pushes the rest. Returns whether skyportd took it.
pub async fn delete(server: &Server, rule: FirewallRule) -> laravel::Result<bool> {
    if rule.server_id != server.id {
        return Err(laravel::abort_with(422, "This rule does not belong to this server."));
    }
    rule.delete().await?;

    push(server).await
}
