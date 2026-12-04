//! HTTP middleware. The `web` group runs, in this order, the framework's session, cookie and CSRF
//! middleware, then `apply_app_settings`, `handle_appearance`, `ensure_user_is_not_suspended`,
//! `require_two_factor`, `record_user_activity`, `secure_headers` and Inertia's `HandleInertiaRequests`, as the PHP
//! panel's `bootstrap/app.php` does. Route middleware (`ensure_admin`, `require_password_confirmation`,
//! the rate limiters) are attached in `src/routes`.

mod access;
mod api;
mod app_settings;
mod appearance;
pub mod audit;
mod daemon;
pub mod handle_inertia_requests;
mod headers;
mod suspended;
mod throttle;
mod two_factor;

pub use access::{
    ensure_admin, forbid_api_keys_while_impersonating, forbid_passkeys_while_impersonating,
    forbid_ssh_keys_while_impersonating, require_password_confirmation,
};
pub use api::{
    ApiRequestId, AuthenticateApiKey, RequireApiPermission, api_security_headers, error_response, throttle_api_docs,
};
pub use app_settings::apply_app_settings;
pub use appearance::handle_appearance;
pub use audit::record_api_activity;
pub use audit::{AuditContext, record_user_activity};
pub use daemon::throttle_daemon;
pub use handle_inertia_requests::HandleInertiaRequests;
pub use headers::{content_security_policy, secure_headers};
pub use suspended::{SUSPENDED_MESSAGE, ensure_user_is_not_suspended};
pub use throttle::{ClientLimiter, throttle_client};
pub use two_factor::{TWO_FACTOR_REQUIRED_MESSAGE, must_set_up_two_factor, require_two_factor};
