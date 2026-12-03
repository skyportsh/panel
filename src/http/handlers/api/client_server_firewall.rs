//! The Client API's server firewall rules (the PHP panel's `Api\V1\Client\ServerFirewallController`),
//! over `services::server_firewall`.

use laravel::prelude::*;
use laravel::routing::Params;
use laravel::validation::ValidationError;
use serde_json::json;

use super::resource;
use super::resources::firewall_rule_attributes;
use super::server_access::{authorize_form_permission, authorize_server_access};
use super::support::{collection_response, empty_response, not_found, paginate_query};
use crate::http::handlers::client::firewall::{IpOrCidr, MAX_RULES_PER_SERVER};
use crate::http::handlers::invalid;
use crate::models::{FirewallRule, Server};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::server_firewall::{self, NewRule};

pub const NOT_FOUND: &str = "The requested firewall rule could not be found.";

/// `GET /api/v1/client/servers/{server}/networking/firewall`: newest first.
pub async fn index(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_server_access(&auth, &server, "firewall.read").await?;

    let query = FirewallRule::query()
        .filter(FirewallRule::server_id.eq(server.id))
        .order_by(FirewallRule::id.desc());
    let page = paginate_query(query, &request).await?;

    Ok(collection_response(
        page,
        "firewall_rule",
        firewall_rule_attributes,
        None,
    ))
}

/// `StoreFirewallRuleRequest`.
#[laravel::input]
#[validate(anyone)]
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

/// Validates a rule, adding the per-server cap error under `rules` alongside any field errors, as
/// PHP's `after` hook does.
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

/// `POST /api/v1/client/servers/{server}/networking/firewall`: stores the rule and pushes the
/// server to skyportd (`meta.daemon_synced`).
pub async fn store(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form_permission(&auth, &server, "firewall.create").await?;
    let input = validate_store(&request, &server).await?;
    authorize_server_access(&auth, &server, "firewall.create").await?;

    let (rule, synced) = server_firewall::create(
        &server,
        NewRule {
            direction: input.direction,
            action: input.action,
            protocol: input.protocol,
            source: input.source,
            port_start: input.port_start,
            port_end: input.port_end,
            notes: input.notes,
        },
    )
    .await?;

    Ok(resource(
        "firewall_rule",
        firewall_rule_attributes(&rule),
        StatusCode::CREATED,
        Some(json!({ "daemon_synced": synced })),
    ))
}

/// `DELETE /api/v1/client/servers/{server}/networking/firewall/{rule}`.
pub async fn destroy(
    auth: ApiAuth,
    server: Server,
    Params((_, rule)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let rule = FirewallRule::find(rule).await?.ok_or_else(|| laravel::abort(404))?;
    authorize_server_access(&auth, &server, "firewall.delete").await?;
    if rule.server_id != server.id {
        return Err(not_found(NOT_FOUND));
    }

    server_firewall::delete(&server, rule).await?;

    Ok(empty_response())
}
