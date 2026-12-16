//! Starting and cancelling a server transfer from `/admin/servers` (`ServersController@transfer`
//! and `@cancelTransfer`), over `services::server_transfer`. The dialog polls
//! `servers::show_transfer` for progress.

use laravel::prelude::*;

use super::success;
use crate::models::{Allocation, Node, Server};
use crate::services::server_transfer;

/// The transfer dialog's form.
#[laravel::input]
#[validate(authenticated)]
pub struct StartTransfer {
    #[validate(required, exists(Node::id))]
    target_node_id: i64,
    #[validate(required, exists(Allocation::id))]
    target_allocation_id: i64,
}

/// `POST /admin/servers/{server}/transfer`: a refusal redirects back with a validation error (or
/// answers `422` to JSON requests); a transfer the source daemon wouldn't start comes back with its
/// error as a warning.
pub async fn transfer(server: Server, Valid(input): Valid<StartTransfer>) -> laravel::Result<Redirect> {
    let transfer = match server_transfer::initiate(&server, input.target_node_id, input.target_allocation_id).await {
        Ok(transfer) => transfer,
        Err(error) if error.status() == StatusCode::UNPROCESSABLE_ENTITY => {
            return Err(crate::http::handlers::invalid("transfer", &error.to_string()));
        }
        Err(error) => return Err(error),
    };

    if transfer.status == "failed" {
        let message = transfer
            .error
            .filter(|error| !error.is_empty())
            .unwrap_or_else(|| "Failed to initiate server transfer.".to_owned());
        return Ok(Redirect::back().with("warning", message));
    }

    Ok(success("Server transfer initiated."))
}

/// `POST /admin/servers/{server}/transfer/cancel`.
pub async fn cancel_transfer(server: Server) -> laravel::Result<Redirect> {
    let Some(transfer) = server.active_transfer().await? else {
        return Ok(Redirect::back().with("warning", "No active transfer found."));
    };
    if !server_transfer::cancel(&transfer).await? {
        return Ok(Redirect::back().with("warning", "Transfer is no longer active."));
    }

    Ok(success("Transfer cancelled."))
}
