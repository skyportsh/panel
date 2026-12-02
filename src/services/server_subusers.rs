//! Server subusers. Area B ports the rest of the PHP panel's `ServerSubuserService` here.

use laravel::auth::MustVerifyEmail;
use laravel::db;

use crate::models::User;

/// Links invitations sent to the user's verified email to their account, skipping servers they
/// own or already belong to. Returns how many were linked.
pub async fn link_pending_invitations(user: &User) -> laravel::Result<u64> {
    if !user.has_verified_email() {
        return Ok(0);
    }
    let email = user.email.trim().to_lowercase();
    if email.is_empty() {
        return Ok(0);
    }
    let (id, now) = (user.id, laravel::now().timestamp());

    // The already-linked list goes through a derived table because MySQL can't read the table an
    // UPDATE writes in a plain subquery.
    db::query!(
        "update server_users set user_id = {id}, updated_at = {now}
         where user_id is null and email = {email}
           and server_id not in (select server_id from (select server_id from server_users where user_id = {id}) linked)
           and server_id in (select servers.id from servers where servers.user_id <> {id})"
    )
    .update()
    .await
}
