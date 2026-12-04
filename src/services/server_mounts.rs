//! Mounts: host directories admins bind into servers' containers. The panel checks the paths;
//! skyportd only mounts sources inside the node's `docker.allowed_mounts` directories.

use crate::daemon;
use crate::models::{Mount, Server};

/// Why `path` can't be a mount path, if it can't. `docker run --mount` separates options with
/// commas, so those (and quotes and control characters) are refused outright.
pub fn path_problem(path: &str, what: &str) -> Option<String> {
    let path = path.trim();
    if !path.starts_with('/') {
        return Some(format!("The {what} must be an absolute path, starting with /."));
    }
    if path.split('/').any(|segment| segment == "..") {
        return Some(format!("The {what} may not contain '..'."));
    }
    if path
        .chars()
        .any(|character| matches!(character, ',' | '"' | '\\') || character.is_control())
    {
        return Some(format!(
            "The {what} may not contain commas, quotes, backslashes or control characters."
        ));
    }
    None
}

/// Why `target` can't be where a mount appears in the container, if it can't.
pub fn target_problem(target: &str) -> Option<String> {
    if let Some(problem) = path_problem(target, "container path") {
        return Some(problem);
    }
    let target = target.trim().trim_end_matches('/');
    if target.is_empty() || target == "/home/container" {
        return Some("The container path may not replace / or the server's own files (/home/container).".to_owned());
    }
    None
}

async fn push(server_ids: Vec<i64>) -> laravel::Result<()> {
    for server in Server::query().filter(Server::id.is_in(server_ids)).get().await? {
        daemon::server::push(&server, None).await?;
    }
    Ok(())
}

/// The servers a mount is attached to.
pub async fn server_ids(mount: &Mount) -> laravel::Result<Vec<i64>> {
    Ok(mount
        .servers()
        .query()
        .get()
        .await?
        .into_iter()
        .map(|server| server.id)
        .collect())
}

/// Attaches `mount` to `server` and tells the node. Returns whether it was attached already.
pub async fn attach(server: &Server, mount: &Mount) -> laravel::Result<bool> {
    if server_ids(mount).await?.contains(&server.id) {
        return Ok(true);
    }
    mount.servers().attach(server.id).await?;
    push(vec![server.id]).await?;
    Ok(false)
}

pub async fn detach(server: &Server, mount: &Mount) -> laravel::Result<()> {
    mount.servers().detach(server.id).await?;
    push(vec![server.id]).await
}

/// Tells the nodes of every server using `mount` about a change to it.
pub async fn resync(server_ids: Vec<i64>) -> laravel::Result<()> {
    push(server_ids).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_paths_are_absolute_and_free_of_option_syntax() {
        assert_eq!(path_problem("/srv/shared", "source"), None);
        assert!(path_problem("srv/shared", "source").is_some());
        assert!(path_problem("/srv/../etc", "source").is_some());
        assert!(path_problem("/srv/a,readonly=false", "source").is_some());
        assert!(path_problem("/srv/a\"b", "source").is_some());
        assert!(path_problem("/srv/a\nb", "source").is_some());
        assert_eq!(target_problem("/mnt/maps"), None);
        assert!(target_problem("/").is_some());
        assert!(target_problem("/home/container/").is_some());
        assert_eq!(target_problem("/home/container/maps"), None);
    }
}
