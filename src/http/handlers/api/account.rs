//! The Client API's account endpoints (the PHP panel's `Api\V1\Client\AccountController`, except
//! `show`, which is `client::account`): profile, password, activity log and sessions.

use laravel::config::session::Driver;
use laravel::db::{self, col};
use laravel::hash::Password;
use laravel::model::update;
use laravel::prelude::*;
use laravel::validation::{Field, InputValue, Rule, RuleError, Rules, ValidatesRequest, ValidationRule};
use serde_json::{Map, Value, json};

use super::support::{Listing, collection_response, empty_response, error_response, paginate_query, query_filled};
use super::{activity_attributes, resource, user_attributes};
use crate::http::handlers::invalid;
use crate::models::{User, UserActivity};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::{api_keys, user_sessions};
use crate::support::hashing::verify_password;
use crate::support::time::iso8601;

const PASSWORD_MISMATCH: &str = "The provided password does not match your current password.";

/// `unique:users,email` ignoring the user being updated.
struct UniqueEmail {
    ignore: i64,
}

impl ValidationRule for UniqueEmail {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let Some(email) = field.value.and_then(InputValue::as_str) else {
            return Ok(());
        };
        let taken = User::query()
            .filter(User::email.eq(email) & User::id.ne(self.ignore))
            .exists()
            .await?;
        if taken {
            return Err(field.reject("The :attribute has already been taken."));
        }
        Ok(())
    }
}

/// `profileRules` with the optional `current_password` an email change needs.
#[laravel::input]
pub struct UpdateAccount {
    #[validate(required, max_length(255))]
    pub name: String,
    #[validate(required, email, max_length(255))]
    #[transform(lowercase)]
    pub email: String,
    pub current_password: Option<Password>,
}

impl ValidatesRequest for UpdateAccount {
    async fn authorize(_request: &Request) -> laravel::Result<bool> {
        Ok(true)
    }

    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let ignore = request.extension::<ApiAuth>().map_or(0, |auth| auth.user.id);
        Ok(rules.field("email", [Rule::custom(UniqueEmail { ignore })]))
    }
}

/// The user's password hash as stored now, not as the request loaded it.
async fn current_hash(user_id: i64) -> laravel::Result<String> {
    Ok(User::find(user_id)
        .await?
        .map(|user| user.password.as_str().to_owned())
        .unwrap_or_default())
}

async fn password_matches(password: &str, user_id: i64) -> laravel::Result<bool> {
    let hash = current_hash(user_id).await?;
    Ok(!hash.is_empty() && verify_password(password, &hash).await)
}

/// `PATCH /api/v1/client/account`: the name and email. A new email needs the current password,
/// must be verified again and revokes every session, remember token and cached key; otherwise
/// the owner's cached keys are forgotten so they pick up the change.
pub async fn update(auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let input: UpdateAccount = request.validate().await?;
    let mut user = auth.user;
    let email_changed = input.email != user.email.to_lowercase();

    if email_changed {
        let Some(password) = input
            .current_password
            .as_ref()
            .filter(|password| !password.as_str().is_empty())
        else {
            return Err(invalid(
                "current_password",
                "Your current password is required to change your email address.",
            ));
        };
        if !password_matches(password.as_str(), user.id).await? {
            return Err(invalid("current_password", PASSWORD_MISMATCH));
        }

        let previous_email = user.email.clone();
        update!(user {
            name: input.name,
            email: input.email,
            email_verified_at: None
        })
        .await?;
        user_sessions::revoke_all_for_email_change(user.id, None, &previous_email).await?;
    } else {
        update!(user {
            name: input.name,
            email: input.email
        })
        .await?;
        api_keys::flush_cache_for_user(user.id).await?;
    }

    Ok(resource("user", user_attributes(&user), StatusCode::OK, None))
}

/// `current_password` and a new password passing `Password::defaults()`, confirmed.
#[laravel::input]
#[validate(anyone)]
pub struct UpdateAccountPassword {
    #[validate(required)]
    pub current_password: Password,
    #[validate(required, password, confirmed)]
    pub password: Password,
}

/// `PUT /api/v1/client/account/password`: changes the password and revokes every session,
/// remember token and cached key of the user, the calling key's included.
pub async fn update_password(auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let input: UpdateAccountPassword = request.validate().await?;
    let mut user = auth.user;
    if !password_matches(input.current_password.as_str(), user.id).await? {
        return Err(invalid("current_password", PASSWORD_MISMATCH));
    }

    let hash = laravel::hash::make(input.password.as_str()).await?;
    update!(user { password: hash }).await?;
    user_sessions::revoke_all(user.id, None).await?;

    Ok(resource(
        "account_password",
        json!({ "updated": true }),
        StatusCode::OK,
        None,
    ))
}

/// `GET /api/v1/client/account/activity`: the user's activity log, newest first, filtered by
/// `?method=` and `?search=` (action or path), with admin-only context removed.
pub async fn activity(auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let mut query = UserActivity::query()
        .filter(UserActivity::user_id.eq(auth.user.id))
        .order_by(UserActivity::id.desc());
    if let Some(method) = query_filled(&request, "method") {
        query = query.filter(UserActivity::method.eq(method.to_uppercase()));
    }
    if let Some(search) = query_filled(&request, "search") {
        query = query.filter(UserActivity::action.contains(&search) | UserActivity::path.contains(&search));
    }

    let page = paginate_query(query, &request).await?;
    Ok(collection_response(
        page,
        "activity",
        |activity| activity_attributes(activity, true),
        None,
    ))
}

/// The session driver as `config('session.driver')` names it.
fn driver_name(driver: &Driver) -> String {
    match driver {
        Driver::File => "file".to_owned(),
        Driver::Database => "database".to_owned(),
        Driver::Redis => "redis".to_owned(),
        Driver::Cookie => "cookie".to_owned(),
        Driver::Memory => "memory".to_owned(),
        Driver::Custom(name) => name.clone(),
    }
}

fn sessions_table() -> laravel::Result<db::Builder> {
    let config = &laravel::config().session;
    let connection = match &config.connection {
        Some(name) => db::connection(name)?,
        None => db::default_connection()?,
    };
    Ok(connection.table(config.table.as_str()))
}

/// `GET /api/v1/client/account/sessions`: the user's active browser sessions, when sessions are
/// stored in the database (`meta.managed`).
pub async fn sessions(auth: ApiAuth) -> laravel::Result<Response> {
    let config = &laravel::config().session;
    if config.driver != Driver::Database {
        let mut meta = Map::new();
        meta.insert("session_driver".to_owned(), json!(driver_name(&config.driver)));
        meta.insert("managed".to_owned(), json!(false));
        return Ok(collection_response(
            Vec::<Value>::new(),
            "session",
            Value::clone,
            Some(meta),
        ));
    }

    let threshold = laravel::now().timestamp().as_second() - config.lifetime.as_secs() as i64;
    let rows: Vec<(String, Option<String>, Option<String>, i64)> = sessions_table()?
        .filter(col("user_id").eq(auth.user.id) & col("last_activity").ge(threshold))
        .order_by(col("last_activity").desc())
        .select(["id", "ip_address", "user_agent", "last_activity"])
        .get()
        .await?;
    let sessions: Vec<Value> = rows
        .into_iter()
        .map(|(id, ip_address, user_agent, last_activity)| {
            let last_activity_at = laravel::time::Timestamp::from_second(last_activity)
                .map(|timestamp| iso8601(&timestamp))
                .ok();
            json!({
                "id": id,
                "ip_address": ip_address,
                "user_agent": user_agent,
                "last_activity_at": last_activity_at,
            })
        })
        .collect();

    let mut meta = Map::new();
    meta.insert("session_driver".to_owned(), json!("database"));
    meta.insert("managed".to_owned(), json!(true));
    Ok(collection_response(
        Listing::Plain(sessions),
        "session",
        Value::clone,
        Some(meta),
    ))
}

/// `DELETE /api/v1/client/account/sessions/{session}`: signs one of the user's sessions out and
/// rotates the remember token. The activity log records the path with the ID redacted.
pub async fn destroy_session(auth: ApiAuth, Params(session): Params<String>) -> laravel::Result<Response> {
    if laravel::config().session.driver != Driver::Database {
        return Ok(error_response(
            "SessionDriverUnsupported",
            StatusCode::UNPROCESSABLE_ENTITY,
            "Session revocation is only available when the database session driver is enabled.",
            None,
        ));
    }

    let deleted = sessions_table()?
        .filter(col("id").eq(&session) & col("user_id").eq(auth.user.id))
        .delete()
        .await?;
    if deleted == 0 {
        return Ok(error_response(
            "NotFoundHttpException",
            StatusCode::NOT_FOUND,
            "Session not found.",
            None,
        ));
    }
    user_sessions::rotate_remember_token(auth.user.id).await?;

    Ok(empty_response())
}
