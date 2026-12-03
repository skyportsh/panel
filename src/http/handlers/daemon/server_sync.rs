//! `GET /api/daemon/servers/{server}/sync` (the PHP panel's `Daemon\ServerSyncController`): a
//! daemon fetches the definition of a server the panel expects on its node.

use std::collections::HashMap;

use laravel::prelude::*;
use laravel::validation::InvalidInput;
use serde_json::json;

use super::{MISSING_SECRET, daemon_secret, is_uuid, message};
use crate::models::{Node, Server};
use crate::services::{node_configuration, panel_version, server_configuration};
use crate::support::hashing::hash_equals;

/// The identity a sync request carries in its query string, after the PHP rules
/// `uuid: required|uuid`, `version: required|string|max:50`, `protocol_version: required|integer|min:1`.
struct SyncQuery {
    uuid: String,
    protocol_version: i64,
}

fn validate_query(request: &Request) -> laravel::Result<SyncQuery> {
    let query: HashMap<String, String> =
        url::form_urlencoded::parse(request.uri().query().unwrap_or_default().as_bytes())
            .map(|(key, value)| (key.into_owned(), value.trim().to_owned()))
            .collect();
    let field = |name: &str| query.get(name).map(String::as_str).filter(|value| !value.is_empty());
    let mut errors = InvalidInput::new();

    let uuid = field("uuid");
    match uuid {
        None => {
            errors.add("uuid", "The uuid field is required.");
        }
        Some(uuid) if !is_uuid(uuid) => {
            errors.add("uuid", "The uuid field must be a valid UUID.");
        }
        Some(_) => {}
    }
    match field("version") {
        None => {
            errors.add("version", "The version field is required.");
        }
        Some(version) if version.chars().count() > 50 => {
            errors.add("version", "The version field must not be greater than 50 characters.");
        }
        Some(_) => {}
    }
    let protocol_version = field("protocol_version").map(str::parse::<i64>);
    match &protocol_version {
        None => {
            errors.add("protocol_version", "The protocol version field is required.");
        }
        Some(Err(_)) => {
            errors.add("protocol_version", "The protocol version field must be an integer.");
        }
        Some(Ok(version)) if *version < 1 => {
            errors.add("protocol_version", "The protocol version field must be at least 1.");
        }
        Some(Ok(_)) => {}
    }

    if !errors.is_empty() {
        return Err(errors.into());
    }

    Ok(SyncQuery {
        uuid: uuid.unwrap_or_default().to_owned(),
        protocol_version: protocol_version.and_then(Result::ok).unwrap_or_default(),
    })
}

pub async fn show(server: Server, request: Request) -> laravel::Result<Response> {
    let Some(secret) = daemon_secret(&request) else {
        return Ok(message(StatusCode::UNAUTHORIZED, MISSING_SECRET));
    };
    let credential = node_configuration::credential_for_secret(&secret).await?;
    let node = match credential {
        Some(credential) => Node::find(credential.node_id).await?,
        None => None,
    };
    let Some(node) = node else {
        return Ok(message(StatusCode::UNAUTHORIZED, "The daemon secret is invalid."));
    };
    if server.node_id != node.id {
        return Ok(message(
            StatusCode::FORBIDDEN,
            "The server does not belong to this node.",
        ));
    }

    let query = validate_query(&request)?;

    // c0cd3e8: the daemon must prove it is the node's daemon, not just hold its secret.
    let identity_matches = node
        .daemon_uuid
        .as_deref()
        .is_some_and(|expected| !expected.is_empty() && hash_equals(expected, &query.uuid));
    if !identity_matches {
        return Ok(message(
            StatusCode::FORBIDDEN,
            "The daemon identity does not match this node.",
        ));
    }
    if let Err(error) = panel_version::ensure_compatible(query.protocol_version) {
        return Ok(message(StatusCode::UNPROCESSABLE_ENTITY, &error));
    }

    Ok(match server_configuration::payload(&server).await? {
        Some(payload) => Json(json!({ "server": payload })).into_response(),
        // PHP lets the InvalidArgumentException surface as a 500.
        None => message(
            StatusCode::INTERNAL_SERVER_ERROR,
            server_configuration::MISSING_PRIMARY_ALLOCATION,
        ),
    })
}
