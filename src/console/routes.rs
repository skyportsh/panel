//! Commands that keep the front end's route helpers and the parity checklist in step with the
//! router.

use laravel::Application;
use laravel::console::{Console, command};

use crate::routes::{Area, manifest::ROUTES};

/// Generate the front end's `@/routes` and `@/actions` modules from the route manifest.
#[command("wayfinder:generate")]
pub async fn wayfinder_generate(console: &mut Console) -> laravel::Result<()> {
    let resources = laravel::config().app.resource_path("js");
    let written = crate::support::wayfinder::write(&resources)?;
    console.success(format!("Generated {written} route modules in {}.", resources.display()));

    Ok(())
}

/// Print the parity checklist of the PHP panel's routes as Markdown.
#[command("routes:parity")]
pub async fn routes_parity(app: &Application, console: &mut Console) -> laravel::Result<()> {
    console.line(parity_markdown(app));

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

/// PHP routes the Rust panel deliberately doesn't register: the framework serves local storage
/// through its own disk mount (`/storage/private/local`, with signed URLs), and the PHP panel never
/// issues temporary URLs for `/storage/{path}`.
pub const NOT_APPLICABLE: &[&str] = &["/storage/{path}"];

/// Whether the route is listed as not applicable to the Rust panel.
pub fn is_not_applicable(spec: &crate::routes::RouteSpec) -> bool {
    NOT_APPLICABLE.contains(&spec.uri)
}

/// The checklist `docs/rust-port.md` embeds, one table per area.
pub fn parity_markdown(app: &Application) -> String {
    let mut out = String::new();
    for area in [Area::Foundation, Area::Admin, Area::Client, Area::Api, Area::Framework] {
        let specs: Vec<_> = ROUTES.iter().filter(|spec| spec.area == area).collect();
        let done = specs.iter().filter(|spec| is_ported(app, spec)).count();
        let not_applicable = specs.iter().filter(|spec| is_not_applicable(spec)).count();
        let extra = if not_applicable > 0 {
            format!(", {not_applicable} n/a")
        } else {
            String::new()
        };
        out.push_str(&format!(
            "### {} ({done}/{} done{extra})\n\n",
            area.title(),
            specs.len()
        ));
        out.push_str("| Status | Method | URI | Name | PHP action |\n|---|---|---|---|---|\n");
        for spec in specs {
            let status = if is_ported(app, spec) {
                "done"
            } else if is_not_applicable(spec) {
                "n/a"
            } else {
                "todo"
            };
            let name = if spec.name.is_empty() { "-" } else { spec.name };
            let action = spec.action.rsplit('\\').next().unwrap_or(spec.action);
            out.push_str(&format!(
                "| {status} | {} | `{}` | {name} | `{action}` |\n",
                spec.methods.join("\\|"),
                spec.uri
            ));
        }
        out.push('\n');
    }
    out
}
