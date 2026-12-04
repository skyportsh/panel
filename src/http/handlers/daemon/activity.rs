//! `POST /api/daemon/activity`: server activity skyportd saw first-hand (console commands, power
//! actions over the websocket, SFTP changes), sent in batches.

use laravel::prelude::*;
use laravel::validation::ValidRequest;
use serde_json::json;

use super::{authenticated_node, daemon_secret};
use crate::services::server_activity;

#[laravel::input]
#[validate(anyone)]
pub struct DaemonActivity {
    #[validate(required, uuid)]
    pub uuid: String,
    #[validate(required, max_length(50))]
    pub version: String,
    #[validate(required, min_value(1))]
    pub protocol_version: i64,
    #[serde(default)]
    pub events: Vec<serde_json::Value>,
}

pub async fn store(input: ValidRequest<DaemonActivity>) -> laravel::Result<Response> {
    let secret = daemon_secret(input.request());
    let (input, _) = input.into_parts();
    let node = match authenticated_node(secret, &input.uuid, input.protocol_version).await? {
        Ok(node) => node,
        Err(response) => return Ok(response),
    };

    let recorded = server_activity::record_daemon_events(node.id, input.events).await?;

    Ok(Json(json!({ "ok": true, "recorded": recorded })).into_response())
}
