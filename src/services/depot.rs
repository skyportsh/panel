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

/// The category with `key`.
pub fn category(key: &str) -> Option<&'static Value> {
    CATALOG["categories"]
        .as_array()?
        .iter()
        .find(|category| category["key"] == key)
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
        assert_eq!(items().len(), 20);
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
        let expectations: [(&str, &[&str]); 7] = [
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
            ("minecraft-sponge", &[".sha1 // empty'", "sha1sum -c -"]),
            (
                "voice-teamspeak3",
                &[".linux.x86_64.checksum // empty'", "sha256sum -c -"],
            ),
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
            "game-ark",
            "game-cs2",
            "game-insurgency",
            "game-source-custom",
            "voice-teamspeak3",
        ] {
            let script = script(key);
            assert!(documented.is_match(&script), "{key}");
            assert!(script.contains("curl -fsSL"), "{key}");
        }
    }

    /// Pterodactyl's default eggs all have a depot counterpart (CS:GO as Counter-Strike 2).
    #[test]
    fn the_catalog_covers_pterodactyls_default_eggs() {
        for key in [
            "minecraft-vanilla",
            "minecraft-paper",
            "minecraft-forge",
            "minecraft-bungeecord",
            "minecraft-sponge",
            "game-rust",
            "game-ark",
            "game-cs2",
            "game-source-custom",
            "game-garrysmod",
            "game-insurgency",
            "game-tf2",
            "voice-mumble",
            "voice-teamspeak3",
        ] {
            assert!(find(key).is_some(), "{key} is missing");
        }
        let categories: Vec<&str> = CATALOG["categories"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|category| category["key"].as_str())
            .collect();
        for item in items() {
            assert!(
                categories.contains(&item["category"].as_str().unwrap()),
                "{}",
                text(item, "key")
            );
        }
    }

    #[test]
    fn every_entry_uses_depot_images_and_offers_current_runtimes() {
        let image = Regex::new(r"^ghcr\.io/skyportsh/(images|games|steamcmd):[a-z0-9_.]+$").unwrap();
        for item in items() {
            let images = item["docker_images"].as_object().expect("docker_images is a map");
            assert!(!images.is_empty(), "{}", text(item, "key"));
            for tag in images.values() {
                assert!(image.is_match(tag.as_str().unwrap()), "{tag}");
            }
        }
        let images = |key: &str| find(key).unwrap()["docker_images"].as_object().unwrap().clone();
        for key in [
            "minecraft-vanilla",
            "minecraft-paper",
            "minecraft-fabric",
            "minecraft-forge",
            "minecraft-sponge",
        ] {
            let images = images(key);
            let labels: Vec<&String> = images.keys().collect();
            assert_eq!(
                labels,
                ["Java 25", "Java 21", "Java 17", "Java 16", "Java 11", "Java 8"],
                "{key}"
            );
        }
        assert!(images("runtime-nodejs").contains_key("Node 24"));
        assert!(images("runtime-python").contains_key("Python 3.14"));
    }

    #[test]
    fn steam_installs_provide_the_steam_client_libraries() {
        for key in ["game-ark", "game-cs2", "game-insurgency", "game-source-custom"] {
            let script = script(key);
            assert!(script.contains("+login anonymous"), "{key}");
            assert!(script.contains("/mnt/server/.steam/sdk64/steamclient.so"), "{key}");
        }
        assert!(script("game-source-custom").contains(r#"[[ ! "${SRCDS_APPID}" =~ ^[0-9]{1,7}$ ]]"#));
    }

    #[test]
    fn forge_resolves_promoted_builds_and_supports_legacy_jars() {
        let forge = find("minecraft-forge").unwrap();
        let script = script("minecraft-forge");
        assert!(script.contains("promotions_slim.json"));
        assert!(script.contains("cp \"${ARGS_FILE}\" unix_args.txt"));
        assert!(script.contains("mv \"${LEGACY_JAR}\" \"${SERVER_JARFILE}\""));
        assert!(text(forge, "startup").contains("@unix_args.txt"));
        assert!(text(forge, "startup").contains("-jar {{SERVER_JARFILE}}"));
        assert!(!text(forge, "startup").contains("{{FORGE_VERSION}}"));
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
