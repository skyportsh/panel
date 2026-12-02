//! API key cache maintenance. The rest of the PHP panel's `ApiKeyService` (issuing, verifying and
//! scoping keys) belongs to the API area and lands here when that area is ported.

use std::collections::HashSet;

use laravel::cache;

use crate::models::ApiKey;

/// The cache entry for a key whose secret verified, as the PHP panel names it.
pub fn verified_cache_key(kind: &str, identifier: &str, token_hash: &str) -> String {
    format!("api_key:v1:{kind}:{identifier}:{token_hash}")
}

/// The cache entry recording that no key has this identifier.
pub fn negative_cache_key(kind: &str, identifier: &str) -> String {
    format!("api_key:miss:v1:{kind}:{identifier}")
}

pub async fn flush_cache_for_key(key: &ApiKey) -> laravel::Result<()> {
    if !key.token_hash.is_empty() {
        cache::forget(&verified_cache_key(&key.r#type, &key.identifier, &key.token_hash)).await?;
    }
    cache::forget(&negative_cache_key(&key.r#type, &key.identifier)).await?;

    Ok(())
}

/// Forgets the cached verification of every key the user owns and every key derived from them, so
/// a revoked credential can't keep authenticating from the cache.
pub async fn flush_cache_for_user(user_id: i64) -> laravel::Result<()> {
    let keys = ApiKey::query().filter(ApiKey::user_id.eq(user_id)).get().await?;
    if keys.is_empty() {
        return Ok(());
    }

    let root_ids: Vec<i64> = keys.iter().map(|key| key.id).collect();
    let descendants = descendant_keys(&root_ids).await?;
    for key in keys.iter().chain(&descendants) {
        flush_cache_for_key(key).await?;
    }

    Ok(())
}

/// Every key below the given ones in the parent/child tree, each once, even if the tree has a
/// cycle.
pub async fn descendant_keys(parent_ids: &[i64]) -> laravel::Result<Vec<ApiKey>> {
    let mut visited: HashSet<i64> = parent_ids.iter().copied().collect();
    let mut frontier = parent_ids.to_vec();
    let mut descendants = Vec::new();

    while !frontier.is_empty() {
        let children = ApiKey::query().filter(ApiKey::parent_id.is_in(&frontier)).get().await?;
        frontier = Vec::new();
        for child in children {
            if visited.insert(child.id) {
                frontier.push(child.id);
                descendants.push(child);
            }
        }
    }

    Ok(descendants)
}
