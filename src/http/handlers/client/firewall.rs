//! The firewall page and its rules (`ServerFirewallController`).

use laravel::auth::Authenticated;
use laravel::inertia::{self, props};
use laravel::model::create;
use laravel::prelude::*;
use laravel::routing::Params;
use laravel::validation::{Field, RuleError, ValidationError, ValidationRule};
use serde_json::{Value, json};

use super::{server_summary, sync_back};
use crate::authorize_server_request;
use crate::http::handlers::invalid;
use crate::models::{FirewallRule, Server, User};
use crate::services::server_access;
use crate::support::ip_cidr;
use crate::support::time::iso8601;

/// PHP's `StoreFirewallRuleRequest::MAX_RULES_PER_SERVER`.
pub const MAX_RULES_PER_SERVER: u64 = 50;

pub async fn index(user: Authenticated<User>, server: Server) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("firewall.read")).await?;

    let rules: Vec<Value> = FirewallRule::query()
        .filter(FirewallRule::server_id.eq(server.id))
        .order_by(FirewallRule::created_at.desc())
        .order_by(FirewallRule::id.desc())
        .get()
        .await?
        .into_iter()
        .map(|rule| {
            json!({
                "id": rule.id,
                "direction": rule.direction,
                "action": rule.action,
                "protocol": rule.protocol,
                "source": rule.source,
                "port_start": rule.port_start,
                "port_end": rule.port_end,
                "notes": rule.notes,
                "created_at": rule.created_at.as_ref().map(iso8601),
            })
        })
        .collect();

    Ok(inertia::render(
        "server/networking/firewall",
        props! { rules => rules, server => server_summary(&server) },
    )
    .into_response())
}

/// PHP's `ValidIpOrCidr` rule.
pub struct IpOrCidr;

impl ValidationRule for IpOrCidr {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match field.value.and_then(|value| value.as_str()) {
            Some(value) if ip_cidr::is_valid(value) => Ok(()),
            _ => Err(field.reject("The :attribute must be a valid IPv4/IPv6 address or CIDR range.")),
        }
    }
}

#[laravel::input]
pub struct StoreRule {
    #[validate(required.message("Please select a direction."), one_of("inbound", "outbound"))]
    direction: String,
    #[validate(required.message("Please select an action."), one_of("allow", "deny"))]
    action: String,
    #[validate(required.message("Please select a protocol."), one_of("tcp", "udp", "icmp"))]
    protocol: String,
    #[validate(
        required.message("Please enter a source address."),
        max_length(49).message("The source must be a valid IPv4/IPv6 address or CIDR range."),
        IpOrCidr
    )]
    source: String,
    #[validate(
        required_unless(protocol, "icmp").message("A port or port range is required for TCP and UDP rules."),
        between(1, 65535)
    )]
    port_start: Option<i64>,
    #[validate(
        between(1, 65535),
        gte(port_start).message("The end port must be greater than or equal to the start port.")
    )]
    port_end: Option<i64>,
    #[validate(max_length(255))]
    notes: Option<String>,
}
authorize_server_request!(StoreRule, permission = "firewall.create");

/// Validates a new rule, adding the per-server cap error under `rules` alongside any field errors,
/// as PHP's `after` hook does (the framework has no request-level hook).
async fn validate_store(request: &Request, server: &Server) -> laravel::Result<StoreRule> {
    let validated = request.validate::<StoreRule>().await;
    if let Err(ValidationError::Failed(error)) = validated {
        return Err(error);
    }

    let count = FirewallRule::query()
        .filter(FirewallRule::server_id.eq(server.id))
        .count()
        .await?;
    let full = (count >= MAX_RULES_PER_SERVER)
        .then(|| format!("A server can have at most {MAX_RULES_PER_SERVER} firewall rules."));

    match (validated, full) {
        (Err(ValidationError::Invalid(mut errors)), full) => {
            if let Some(message) = full {
                errors.add("rules", message);
            }
            Err(errors.into())
        }
        (Ok(_), Some(message)) => Err(invalid("rules", &message)),
        (Ok(input), None) => Ok(input),
        (Err(ValidationError::Failed(error)), _) => Err(error),
    }
}

pub async fn store(user: Authenticated<User>, server: Server, request: Request) -> laravel::Result<Response> {
    let input = validate_store(&request, &server).await?;
    server_access::authorize(&user, &server, Some("firewall.create")).await?;

    create!(FirewallRule {
        server_id: server.id,
        direction: input.direction,
        action: input.action,
        protocol: input.protocol,
        source: input.source,
        port_start: input.port_start,
        port_end: input.port_end,
        notes: input.notes,
    })
    .await?;

    sync_back(&server, "Firewall rule created.").await
}

pub async fn destroy(
    user: Authenticated<User>,
    server: Server,
    Params((_, rule)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("firewall.delete")).await?;

    let Some(rule) = FirewallRule::find(rule).await? else {
        return Err(laravel::abort(404));
    };
    if rule.server_id != server.id {
        return Err(laravel::abort_with(422, "This rule does not belong to this server."));
    }
    rule.delete().await?;

    sync_back(&server, "Firewall rule deleted.").await
}
