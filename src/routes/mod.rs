//! Route registration, plus the PHP panel's route names (see [`manifest`]).

pub mod account;
pub mod admin;
pub mod api;
pub mod api_docs;
pub mod channels;
pub mod client;
pub mod manifest;
pub mod web;

/// Which part of the port a route belongs to. `docs/rust-port.md` groups the checklist by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Area {
    /// Auth, account settings and the shell every page shares.
    Foundation,
    /// (A) The admin area under `/admin`.
    Admin,
    /// (B) The client server pages under `/server/{server}` and `/api/client`, and `/home`.
    Client,
    /// (C) The daemon API, the public/client API under `/api/v1`, API docs and local storage.
    Api,
    /// Routes the framework provides, such as the health check.
    Framework,
}

impl Area {
    pub fn title(self) -> &'static str {
        match self {
            Self::Foundation => "Foundation: auth, settings and shell",
            Self::Admin => "(A) Admin",
            Self::Client => "(B) Client server pages",
            Self::Api => "(C) Daemon API, public/client API and API docs",
            Self::Framework => "Framework",
        }
    }
}

/// A route of the PHP panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteSpec {
    pub area: Area,
    /// The PHP route name, or `""` for an unnamed route.
    pub name: &'static str,
    /// The methods, without the `HEAD` every `GET` route also answers.
    pub methods: &'static [&'static str],
    /// The URI pattern, as the Rust router writes it.
    pub uri: &'static str,
    /// The PHP controller action, such as `App\Http\Controllers\HomeController@index`, which names
    /// the front end's `@/actions` module.
    pub action: &'static str,
    /// The parameters bound to a model, which the front end may pass as `{ id }`.
    pub bound: &'static [&'static str],
}

impl RouteSpec {
    /// The URI's parameters in order, such as `["server", "backup"]`.
    pub fn parameters(&self) -> Vec<&'static str> {
        self.uri
            .split('{')
            .skip(1)
            .filter_map(|part| part.split_once('}').map(|(name, _)| name.trim_end_matches('?')))
            .collect()
    }

    pub fn answers(&self, method: &str) -> bool {
        let method = if method.eq_ignore_ascii_case("HEAD") {
            "GET"
        } else {
            method
        };
        self.methods
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(method))
    }
}

/// The PHP route answering `method` at the URI pattern `uri`.
pub fn spec_for(method: &str, uri: &str) -> Option<&'static RouteSpec> {
    manifest::ROUTES
        .iter()
        .find(|spec| spec.uri == uri && spec.answers(method))
}

/// The PHP route name of the route that matched the request, if it has one.
pub fn current_name(request: &laravel::http::Request) -> Option<&'static str> {
    let route = request.current_route()?;
    spec_for(request.method().as_str(), route.uri())
        .map(|spec| spec.name)
        .filter(|name| !name.is_empty())
}

/// The route with a PHP name.
pub fn named(name: &str) -> Option<&'static RouteSpec> {
    manifest::ROUTES.iter().find(|spec| spec.name == name)
}

/// The path of a PHP-named route with its parameters filled in order, such as
/// `path("client.servers.console", &[&7])` → `/server/7/console`. Use it to link to routes that
/// may not be ported yet; for ported routes `route!`/`redirect!` with the handler is preferred.
pub fn path(name: &str, parameters: &[&dyn std::fmt::Display]) -> String {
    let spec = named(name).unwrap_or_else(|| panic!("no route is named [{name}]"));
    let mut path = spec.uri.to_owned();
    for (parameter, value) in spec.parameters().iter().zip(parameters) {
        path = path.replace(&format!("{{{parameter}}}"), &value.to_string());
    }
    path
}
