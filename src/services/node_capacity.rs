//! Whether a node can take a server: maintenance mode and the node's memory and disk limits
//! (Pterodactyl's `NodeRepository::isViable`), each limit stretched by its overallocation
//! percentage. A limit of 0 is unlimited.

use crate::models::{Node, Server};

/// The most a node may hand out: `limit` grown by `overallocate` percent, or `None` (unlimited).
pub fn ceiling(limit: i64, overallocate: i64) -> Option<i64> {
    (limit > 0).then(|| limit + limit * overallocate.max(0) / 100)
}

/// What the node's servers are given, except `excluding` (the server being resized).
pub async fn allocated(node: &Node, excluding: Option<i64>) -> laravel::Result<(i64, i64)> {
    let servers = Server::query().filter(Server::node_id.eq(node.id)).get().await?;

    Ok(servers
        .iter()
        .filter(|server| Some(server.id) != excluding)
        .fold((0, 0), |(memory, disk), server| {
            (memory + server.memory_mib, disk + server.disk_mib)
        }))
}

/// A node's name, maintenance mode and limits.
#[derive(Clone, Debug, Default)]
pub struct Limits {
    pub name: String,
    pub maintenance_mode: bool,
    pub memory_mib: i64,
    pub memory_overallocate: i64,
    pub disk_mib: i64,
    pub disk_overallocate: i64,
}

impl Limits {
    pub fn of(node: &Node) -> Self {
        Self {
            name: node.name.clone(),
            maintenance_mode: node.maintenance_mode,
            memory_mib: node.memory_mib,
            memory_overallocate: node.memory_overallocate,
            disk_mib: node.disk_mib,
            disk_overallocate: node.disk_overallocate,
        }
    }
}

/// Why a node with `node` limits, whose other servers use `used` (memory, disk), can't hold a
/// server with `memory_mib` and `disk_mib`, if it can't.
pub fn refusal(node: &Limits, used: (i64, i64), memory_mib: i64, disk_mib: i64) -> Option<String> {
    if node.maintenance_mode {
        return Some(format!("{} is in maintenance mode.", node.name));
    }
    if let Some(ceiling) = ceiling(node.memory_mib, node.memory_overallocate)
        && used.0 + memory_mib > ceiling
    {
        return Some(format!(
            "{} doesn't have enough memory: {} MiB of {} MiB is free.",
            node.name,
            (ceiling - used.0).max(0),
            ceiling
        ));
    }
    if let Some(ceiling) = ceiling(node.disk_mib, node.disk_overallocate)
        && used.1 + disk_mib > ceiling
    {
        return Some(format!(
            "{} doesn't have enough disk: {} MiB of {} MiB is free.",
            node.name,
            (ceiling - used.1).max(0),
            ceiling
        ));
    }

    None
}

/// Refuses with a `422` when `node` can't hold the server.
pub async fn ensure_fits(node: &Node, excluding: Option<i64>, memory_mib: i64, disk_mib: i64) -> laravel::Result<()> {
    let used = allocated(node, excluding).await?;
    match refusal(&Limits::of(node), used, memory_mib, disk_mib) {
        Some(reason) => Err(laravel::abort_with(422, &reason)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(memory: i64, memory_over: i64, disk: i64, disk_over: i64, maintenance: bool) -> Limits {
        Limits {
            name: "fra-1".to_owned(),
            maintenance_mode: maintenance,
            memory_mib: memory,
            memory_overallocate: memory_over,
            disk_mib: disk,
            disk_overallocate: disk_over,
        }
    }

    #[test]
    fn a_zero_limit_is_unlimited_and_overallocation_stretches_it() {
        assert_eq!(ceiling(0, 50), None);
        assert_eq!(ceiling(1000, 0), Some(1000));
        assert_eq!(ceiling(1000, 25), Some(1250));
        assert_eq!(ceiling(1000, -10), Some(1000));
    }

    #[test]
    fn refusals_name_the_limit_that_is_hit() {
        assert_eq!(refusal(&node(0, 0, 0, 0, false), (1 << 40, 1 << 40), 4096, 4096), None);
        assert_eq!(
            refusal(&node(0, 0, 0, 0, true), (0, 0), 1, 1).as_deref(),
            Some("fra-1 is in maintenance mode.")
        );
        assert_eq!(refusal(&node(8192, 0, 0, 0, false), (4096, 0), 4096, 1), None);
        assert_eq!(
            refusal(&node(8192, 0, 0, 0, false), (4096, 0), 4097, 1).as_deref(),
            Some("fra-1 doesn't have enough memory: 4096 MiB of 8192 MiB is free.")
        );
        assert_eq!(refusal(&node(8192, 50, 0, 0, false), (8192, 0), 4096, 1), None);
        assert_eq!(refusal(&node(0, 0, 10240, 0, false), (10000, 0), 1, 10240), None);
        assert_eq!(
            refusal(&node(0, 0, 10240, 0, false), (0, 10000), 1, 241).as_deref(),
            Some("fra-1 doesn't have enough disk: 240 MiB of 10240 MiB is free.")
        );
    }
}
