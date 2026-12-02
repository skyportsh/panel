use laravel::http::{Next, Request, Response, middleware};

use crate::services::app_settings;

/// Loads the panel settings once for the request and gives the root view the panel's name, as
/// the PHP panel's `ApplyAppSettings` sets `config('app.name')`.
#[middleware]
pub async fn apply_app_settings(request: Request, next: Next) -> laravel::Result<Response> {
    let settings = app_settings::current().await?;
    laravel::view::share("app_name", settings.app_name());

    Ok(next.run(request).await)
}
