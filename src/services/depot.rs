//! `DepotCatalogService`: the built-in catalog of ready-made cargo (the PHP panel's
//! `config/depot.php`, converted to `depot.json` with PHP's own `json_encode`).

use std::sync::LazyLock;

use laravel::str::Str;
use serde_json::{Map, Value, json};

use crate::models::Cargo;
use crate::services::cargo_definitions::{VERSION, arr_get, php_bool, php_string};
use crate::support::time::iso8601;

static CATALOG: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("depot.json")).expect("depot.json should be valid JSON"));

/// The catalog's entries.
pub fn items() -> &'static [Value] {
    CATALOG["items"].as_array().map_or(&[], Vec::as_slice)
}

/// The entry with `key`.
pub fn find(key: &str) -> Option<&'static Value> {
    items().iter().find(|item| item["key"] == key)
}

/// The entry with `key`, or the PHP service's message for an unknown key.
pub fn find_or_fail(key: &str) -> Result<&'static Value, String> {
    find(key).ok_or_else(|| "That depot entry does not exist.".to_owned())
}

fn text(item: &Value, key: &str) -> String {
    item.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn count(item: &Value, key: &str) -> usize {
    match item.get(key) {
        Some(Value::Array(items)) => items.len(),
        Some(Value::Object(map)) => map.len(),
        _ => 0,
    }
}

/// The slug the entry's cargo gets: the slug of its name.
pub fn slug(item: &Value) -> String {
    Str::slug(text(item, "name").as_str())
}

/// The `depot` prop of the cargo page: the catalog, and the ids of installed entries by slug.
pub async fn payload() -> laravel::Result<Value> {
    let entries: Vec<Value> = items()
        .iter()
        .map(|item| {
            json!({
                "key": text(item, "key"),
                "category": text(item, "category"),
                "icon": item.get("icon").and_then(Value::as_str).unwrap_or("box"),
                "name": text(item, "name"),
                "author": text(item, "author"),
                "description": text(item, "description"),
                "slug": slug(item),
                "docker_image_count": count(item, "docker_images"),
                "variable_count": count(item, "variables"),
            })
        })
        .collect();

    let slugs: Vec<String> = items().iter().map(slug).collect();
    let installed: Map<String, Value> = Cargo::query()
        .filter(Cargo::slug.is_in(slugs))
        .get()
        .await?
        .into_iter()
        .map(|cargo| (cargo.slug, Value::from(cargo.id)))
        .collect();

    Ok(json!({
        "source_url": text(&CATALOG, "source_url"),
        "categories": CATALOG["categories"].clone(),
        "items": entries,
        // An empty PHP array is a JSON list.
        "installed": if installed.is_empty() { json!([]) } else { Value::Object(installed) },
    }))
}

/// The cargo definition of an entry (`buildDefinition`). `requires_privileged` is carried as in
/// PHP, but compiling drops it, so a depot install is never privileged.
pub fn build_definition(item: &Value) -> Value {
    let string_or = |key: &str, default: &str| -> String {
        item.get(key)
            .filter(|value| !value.is_null())
            .and_then(|value| php_string(value).ok())
            .unwrap_or_else(|| default.to_owned())
    };
    let list = |key: &str| -> Value {
        match item.get(key) {
            Some(Value::Object(map)) => Value::Array(map.values().cloned().collect()),
            Some(Value::Array(items)) => Value::Array(items.clone()),
            _ => json!([]),
        }
    };

    json!({
        "_comment": "Skyport depot import",
        "meta": {
            "version": VERSION,
            "source": "depot",
            "source_format": "native",
            "update_url": arr_get(item, "update_url").cloned().unwrap_or(Value::Null),
        },
        "exported_at": iso8601(&laravel::time::Timestamp::now()),
        "name": string_or("name", ""),
        "author": string_or("author", ""),
        "description": string_or("description", ""),
        "features": list("features"),
        "docker_images": item.get("docker_images").filter(|value| value.is_object() || value.is_array()).cloned().unwrap_or(json!([])),
        "file_denylist": list("file_denylist"),
        "file_hidden_list": list("file_hidden_list"),
        "startup": string_or("startup", ""),
        "config": {
            "files": string_or("config_files", "{}"),
            "startup": string_or("config_startup", "{}"),
            "logs": string_or("config_logs", "{}"),
            "stop": string_or("config_stop", "stop"),
        },
        "scripts": {
            "installation": {
                "script": string_or("install_script", ""),
                "container": string_or("install_container", ""),
                "entrypoint": string_or("install_entrypoint", "bash"),
                "requires_privileged": item.get("requires_privileged").is_some_and(php_bool),
            },
        },
        "variables": list("variables"),
    })
}

#[cfg(test)]
mod tests {
    use regex::Regex;

    use super::*;
    use crate::services::cargo_definitions::compile;

    fn script(key: &str) -> String {
        text(find(key).expect("the entry should exist"), "install_script")
    }

    #[test]
    fn every_entry_compiles_into_an_unprivileged_cargo() {
        assert_eq!(items().len(), 13);
        for item in items() {
            let cargo = compile(&build_definition(item)).expect("depot entries compile");
            assert_eq!(cargo.slug, slug(item));
            assert_eq!(cargo.source_type, "native");
            assert!(cargo.install_script.starts_with("#!/bin/bash"), "{}", cargo.name);
            assert!(!cargo.cargofile.contains("requires_privileged"));
        }
        assert_eq!(slug(find("game-garrysmod").unwrap()), "garrys-mod");
        assert_eq!(find_or_fail("nope").unwrap_err(), "That depot entry does not exist.");
    }

    /// 8087d69: downloads are verified against the upstream checksums.
    #[test]
    fn install_scripts_verify_downloads_against_upstream_checksums() {
        let expectations: [(&str, &[&str]); 5] = [
            (
                "minecraft-vanilla",
                &[".downloads.server.sha1 // empty'", "sha1sum -c -"],
            ),
            ("minecraft-forge", &["\"${INSTALLER_URL}.sha1\"", "sha1sum -c -"]),
            (
                "minecraft-neoforge",
                &[
                    "\"${INSTALLER_URL}.sha256\"",
                    ".[0].binary.package.checksum // empty",
                    "echo \"${JRE_SHA256}  /tmp/jre.tar.gz\" | sha256sum -c -",
                ],
            ),
            ("minecraft-paper", &["sha256sum -c -"]),
            ("minecraft-velocity", &["sha256sum -c -"]),
        ];
        for (key, fragments) in expectations {
            let script = script(key);
            for fragment in fragments {
                assert!(script.contains(fragment), "{key} lacks {fragment}");
            }
            assert!(script.contains("exit 1"), "{key}");
        }

        let documented = Regex::new("no (published checksum|upstream hash)").unwrap();
        for key in [
            "minecraft-fabric",
            "minecraft-bungeecord",
            "game-rust",
            "game-garrysmod",
            "game-tf2",
        ] {
            let script = script(key);
            assert!(documented.is_match(&script), "{key}");
            assert!(script.contains("curl -fsSL"), "{key}");
        }
    }

    #[test]
    fn every_download_uses_https_and_curl_fail() {
        let curl = Regex::new(r"\bcurl\s+(-\S+)").unwrap();
        for item in items() {
            let key = text(item, "key");
            let script = text(item, "install_script");
            assert!(!script.contains("http://"), "{key}");
            assert!(!script.contains("wget "), "{key} uses wget");
            for flags in curl.captures_iter(&script) {
                assert!(flags[1].contains('f'), "{key} has a curl call without --fail");
            }
        }
    }
}
