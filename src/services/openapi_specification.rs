//! The OpenAPI 3.1 document and the docs page's endpoint catalog (the PHP panel's
//! `OpenApiSpecificationService`).
//!
//! Both are compact JSON files (`openapi_specification/{openapi,catalog}.json`), first dumped from
//! the PHP service so the served document stayed byte-for-byte PHP's (with the same ETag), and now
//! edited directly. They hold placeholders for the panel URL and version, filled in here.

use serde_json::Value;

use crate::config::api::{self, Api};
use crate::services::panel_version;

const DOCUMENT: &str = include_str!("openapi_specification/openapi.json");
const CATALOG: &str = include_str!("openapi_specification/catalog.json");
const URL_PLACEHOLDER: &str = "\"__SKYPORT_APP_URL__\"";
const VERSION_PLACEHOLDER: &str = "\"version\":\"__SKYPORT_VERSION__\"";

/// The OpenAPI document as JSON. Unless versions are exposed, `info.version` is the API version
/// and `info.x-protocol-version` is left out.
pub fn document(expose_version: bool) -> String {
    let url = laravel::config().app.url.trim_end_matches('/').to_owned();
    let url = serde_json::to_string(&url).expect("a string serializes");
    let protocol = format!(",\"x-protocol-version\":{}", panel_version::protocol());

    let document = DOCUMENT.replacen(URL_PLACEHOLDER, &url, 1);
    if expose_version {
        let version = serde_json::to_string(&panel_version::current()).expect("a string serializes");
        document.replacen(VERSION_PLACEHOLDER, &format!("\"version\":{version}"), 1)
    } else {
        document
            .replacen(VERSION_PLACEHOLDER, &format!("\"version\":\"{}\"", api::VERSION), 1)
            .replacen(&protocol, "", 1)
    }
}

/// The endpoints as the interactive docs page lists them.
pub fn catalog() -> Value {
    serde_json::from_str(CATALOG).expect("the endpoint catalog is valid JSON")
}

/// Whether the configured document exposes versions.
pub fn exposes_version() -> bool {
    Api::current().expose_version()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_dump_has_each_placeholder_once() {
        for placeholder in [
            super::URL_PLACEHOLDER,
            super::VERSION_PLACEHOLDER,
            ",\"x-protocol-version\":3",
        ] {
            assert_eq!(super::DOCUMENT.matches(placeholder).count(), 1, "{placeholder}");
        }
        assert!(
            super::catalog()
                .as_array()
                .is_some_and(|endpoints| endpoints.len() > 100)
        );
    }

    /// Replaces each `{parameter}` with `{}`, since the manifest and the catalog name some
    /// parameters differently.
    fn shape(path: &str) -> String {
        let mut shaped = String::with_capacity(path.len());
        let mut in_parameter = false;
        for character in path.chars() {
            match character {
                '{' => {
                    in_parameter = true;
                    shaped.push_str("{}");
                }
                '}' => in_parameter = false,
                _ if in_parameter => {}
                _ => shaped.push(character),
            }
        }
        shaped
    }

    #[test]
    fn the_catalog_lists_every_api_route_and_nothing_else() {
        use std::collections::BTreeSet;

        let routes: BTreeSet<(String, String)> = crate::routes::manifest::ROUTES
            .iter()
            .filter(|route| route.uri.starts_with("/api/v1"))
            .flat_map(|route| {
                route
                    .methods
                    .iter()
                    .filter(|method| **method != "HEAD")
                    .map(|method| ((*method).to_owned(), shape(route.uri)))
            })
            .collect();
        let catalog: BTreeSet<(String, String)> = super::catalog()
            .as_array()
            .expect("the catalog is a list")
            .iter()
            .map(|endpoint| {
                (
                    endpoint["method"].as_str().expect("a method").to_owned(),
                    shape(endpoint["path"].as_str().expect("a path")),
                )
            })
            .collect();

        let undocumented: Vec<_> = routes.difference(&catalog).collect();
        let unrouted: Vec<_> = catalog.difference(&routes).collect();
        assert!(
            undocumented.is_empty(),
            "API routes missing from the catalog: {undocumented:?}"
        );
        assert!(unrouted.is_empty(), "catalog entries without a route: {unrouted:?}");
    }

    #[test]
    fn examples_use_the_current_protocol_version() {
        let protocol = format!("\"protocol_version\":{}", crate::services::panel_version::protocol());
        for (name, json) in [("openapi.json", super::DOCUMENT), ("catalog.json", super::CATALOG)] {
            for (index, key) in json.match_indices("\"protocol_version\":") {
                let example = json[index + key.len()..].starts_with(|character: char| character.is_ascii_digit());
                assert!(
                    !example || json[index..].starts_with(&protocol),
                    "{name} has an example with an old protocol version"
                );
            }
        }
    }
}
