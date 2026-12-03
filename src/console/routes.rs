//! The command that keeps the front end's route helpers in step with the router, and the check
//! that the router registers every route in the manifest.

use laravel::Application;
use laravel::console::{Console, command};

use crate::routes::manifest::ROUTES;

/// Generate the front end's `@/routes` and `@/actions` modules from the route manifest.
#[command("wayfinder:generate")]
pub async fn wayfinder_generate(console: &mut Console) -> laravel::Result<()> {
    let resources = laravel::config().app.resource_path("js");
    let written = crate::support::wayfinder::write(&resources)?;
    console.success(format!("Generated {written} route modules in {}.", resources.display()));

    Ok(())
}

/// Whether the router registers a route at the spec's URI for each of its methods.
pub fn is_ported(app: &Application, spec: &crate::routes::RouteSpec) -> bool {
    // The framework answers health checks itself (`.health("/up")` in `src/app.rs`), outside the
    // route table.
    if spec.uri == "/up" {
        return true;
    }
    let routes = app.routes();
    spec.methods.iter().all(|method| {
        routes.iter().any(|route| {
            route.uri == spec.uri
                && route
                    .methods
                    .iter()
                    .any(|candidate| candidate == "ANY" || candidate.eq_ignore_ascii_case(method))
        })
    })
}

/// Manifest routes the panel deliberately doesn't register: the framework serves local storage
/// through its own disk mount (`/storage/private/local`, with signed URLs), and nothing issues
/// temporary URLs for `/storage/{path}`.
pub const NOT_APPLICABLE: &[&str] = &["/storage/{path}"];

/// Whether the route is listed as not applicable to the Rust panel.
pub fn is_not_applicable(spec: &crate::routes::RouteSpec) -> bool {
    NOT_APPLICABLE.contains(&spec.uri)
}

/// The manifest routes the router doesn't register (and that aren't listed as not applicable).
pub fn missing_routes(app: &Application) -> Vec<String> {
    ROUTES
        .iter()
        .filter(|spec| !is_ported(app, spec) && !is_not_applicable(spec))
        .map(|spec| format!("{} {}", spec.methods.join("|"), spec.uri))
        .collect()
}
