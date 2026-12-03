//! A node's allocations (the PHP panel's `NodeAllocationService` and the `after` checks of
//! `StoreNodeAllocationRequest`): adding a port or a range of ports, and deleting allocations no
//! server uses and no transfer reserved. Refusals are validation errors on `allocation`, as PHP's
//! `ValidationException`s are.

use laravel::model::{Relation, create};
use laravel::validation::InvalidInput;

use crate::config::api::MAX_ALLOCATION_RANGE;
use crate::models::{Allocation, Node, ServerTransfer};
use crate::services::server_management::reserved_by_transfer;

pub const FOREIGN_ALLOCATION: &str = "This allocation does not belong to this node.";
pub const ASSIGNED: &str = "This allocation is assigned to a server and cannot be deleted.";
pub const RESERVED: &str = "This allocation is reserved for an in-progress server transfer and cannot be deleted.";

/// What an allocation request asks for: one `port` (`single`) or `start_port` to `end_port`
/// (`range`) on `bind_ip`.
#[derive(Debug, Clone)]
pub struct NewAllocations {
    pub mode: String,
    pub bind_ip: String,
    pub ip_alias: Option<String>,
    pub port: Option<i64>,
    pub start_port: Option<i64>,
    pub end_port: Option<i64>,
}

fn rejection(field: &str, message: impl Into<String>) -> laravel::Error {
    let mut errors = InvalidInput::new();
    errors.add(field, message.into());
    errors.into()
}

impl NewAllocations {
    /// The ports to allocate, or the `after` hook's errors: the ports the mode needs, their order
    /// and the range limit (`api.limits.max_allocation_range`).
    pub fn ports(&self) -> Result<Vec<i64>, InvalidInput> {
        let mut errors = InvalidInput::new();
        if self.mode == "single" {
            return match self.port {
                Some(port) => Ok(vec![port]),
                None => {
                    errors.add("port", "Please choose a port.");
                    Err(errors)
                }
            };
        }

        if self.start_port.is_none() {
            errors.add("start_port", "Please choose a starting port.");
        }
        if self.end_port.is_none() {
            errors.add("end_port", "Please choose an ending port.");
        }
        let max_range = MAX_ALLOCATION_RANGE.max(1);
        if let (Some(start), Some(end)) = (self.start_port, self.end_port) {
            if end < start {
                errors.add(
                    "end_port",
                    "The ending port must be greater than or equal to the starting port.",
                );
            } else if end - start + 1 > max_range {
                errors.add(
                    "end_port",
                    format!("Allocation port range cannot exceed {max_range} ports per request."),
                );
            }
        }

        match (self.start_port, self.end_port) {
            (Some(start), Some(end)) if errors.is_empty() => Ok((start..=end).collect()),
            _ => Err(errors),
        }
    }
}

/// `create`: the allocations for the requested ports, created when they don't exist yet
/// (`firstOrCreate` on node, bind IP and port), in port order. The alias defaults to the node's
/// FQDN.
pub async fn create(node: &Node, request: &NewAllocations) -> laravel::Result<Vec<Allocation>> {
    let ports = request.ports()?;
    let alias = request
        .ip_alias
        .clone()
        .filter(|alias| !alias.is_empty())
        .unwrap_or_else(|| node.fqdn.clone());

    let mut allocations = Vec::with_capacity(ports.len());
    for port in ports {
        let existing = Allocation::query()
            .filter(Allocation::node_id.eq(node.id))
            .filter(Allocation::bind_ip.eq(request.bind_ip.clone()))
            .filter(Allocation::port.eq(port))
            .first()
            .await?;
        let allocation = match existing {
            Some(allocation) => allocation,
            None => {
                create!(Allocation {
                    node_id: node.id,
                    bind_ip: request.bind_ip.clone(),
                    port: port,
                    ip_alias: Some(alias.clone()),
                })
                .await?
            }
        };
        allocations.push(allocation);
    }

    Ok(allocations)
}

/// `delete`: deletes one of the node's allocations, unless a server uses it (assigned or as its
/// primary) or an active transfer reserved it.
pub async fn delete(node: &Node, allocation: &Allocation) -> laravel::Result<()> {
    if allocation.node_id != node.id {
        return Err(rejection("allocation", FOREIGN_ALLOCATION));
    }
    let primary = Allocation::query()
        .filter(Allocation::id.eq(allocation.id) & Allocation::server.exists())
        .exists()
        .await?;
    if allocation.server_id.is_some() || primary {
        return Err(rejection("allocation", ASSIGNED));
    }
    if reserved_by_transfer(allocation.id, None).await? {
        return Err(rejection("allocation", RESERVED));
    }

    Allocation::query()
        .filter(Allocation::id.eq(allocation.id))
        .delete()
        .await?;
    Ok(())
}

/// `bulkDelete`: deletes the node's allocations among `ids` and returns how many; none when one of
/// them is assigned to a server or reserved by an active transfer. IDs of other nodes are skipped.
pub async fn bulk_delete(node: &Node, ids: &[i64]) -> laravel::Result<u64> {
    let reserved = ServerTransfer::query()
        .filter(ServerTransfer::status.is_in(ServerTransfer::ACTIVE_STATUSES))
        .select_column(ServerTransfer::target_allocation_id);
    let in_use = Allocation::query()
        .filter(Allocation::id.is_in(ids) & Allocation::node_id.eq(node.id))
        .filter(Allocation::server_id.is_not_null() | Allocation::server.exists() | Allocation::id.is_in(reserved))
        .count()
        .await?;
    if in_use > 0 {
        let noun = if in_use == 1 { "allocation" } else { "allocations" };
        return Err(rejection(
            "allocation",
            format!("{in_use} {noun} assigned to a server and cannot be deleted."),
        ));
    }

    // The same conditions again, so an allocation claimed meanwhile is kept.
    let reserved = ServerTransfer::query()
        .filter(ServerTransfer::status.is_in(ServerTransfer::ACTIVE_STATUSES))
        .select_column(ServerTransfer::target_allocation_id);
    Allocation::query()
        .filter(Allocation::id.is_in(ids) & Allocation::node_id.eq(node.id))
        .filter(Allocation::server_id.is_null())
        .filter(!Allocation::server.exists())
        .filter(Allocation::id.is_not_in(reserved))
        .delete()
        .await
}
