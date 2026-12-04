//! The depot: ready-made cargo (server types) and the images they run on.
//!
//! The depot repository publishes an index (schema 1) with every entry's version and changelog and
//! each image's build history. The panel fetches it every hour (`depot:refresh`) and keeps the
//! latest copy in `depot_snapshots`; until the first fetch succeeds it uses the copy built into the
//! binary (`depot.json`, the same format without build history). Cargo installed from the depot
//! remembers its entry and version, so the panel can show which cargo has an update, apply it when
//! an admin asks, and keep a history of both.

use std::sync::LazyLock;

use laravel::http::Method;
use laravel::http::client::{self, Client};
use laravel::model::{create, update};
use laravel::str::Str;
use laravel::time::{Timestamp, ToSpan};
use regex::Regex;
use serde_json::{Map, Value, json};

use crate::models::{Cargo, DepotSnapshot, DepotUpdate};
use crate::services::cargo_definitions::{self, DefinitionError, VERSION, arr_get, php_bool, php_string};
use crate::services::{app_settings, cargo_bays};
use crate::support::time::{iso8601, iso8601_opt};

/// Where the depot repository's CI publishes the index.
pub const DEFAULT_INDEX_URL: &str = "https://raw.githubusercontent.com/skyportsh/depot/index/index.json";
/// The index format this panel reads.
pub const SCHEMA: i64 = 1;
/// The largest index the panel accepts.
const MAX_INDEX_BYTES: usize = 16 * 1024 * 1024;
const FETCH_TIMEOUT_SECONDS: i64 = 30;

static BUILT_IN: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("depot.json")).expect("depot.json should be valid JSON"));
static KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[a-z0-9]+(-[a-z0-9]+)*\z").unwrap());

/// Where the catalog in use came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The copy built into the panel.
    BuiltIn,
    /// An index fetched from the depot.
    Fetched {
        commit: Option<String>,
        generated_at: Option<Timestamp>,
        fetched_at: Option<Timestamp>,
    },
}

/// A depot index: its categories, entries and images.
#[derive(Debug, Clone)]
pub struct Catalog {
    index: Value,
    source: Source,
}

impl Catalog {
    /// The catalog built into the panel.
    pub fn built_in() -> Self {
        Self {
            index: BUILT_IN.clone(),
            source: Source::BuiltIn,
        }
    }

    /// The latest fetched index, or the built-in catalog when there is none (or it no longer
    /// reads as a valid index).
    pub async fn current() -> laravel::Result<Self> {
        let Some(snapshot) = latest_snapshot().await? else {
            return Ok(Self::built_in());
        };
        let Ok(index) = serde_json::from_str::<Value>(&snapshot.body) else {
            return Ok(Self::built_in());
        };
        if validate(&index).is_err() {
            return Ok(Self::built_in());
        }

        Ok(Self {
            index,
            source: Source::Fetched {
                commit: snapshot.commit,
                generated_at: snapshot.generated_at,
                fetched_at: snapshot.updated_at,
            },
        })
    }

    pub const fn source(&self) -> &Source {
        &self.source
    }

    /// The entries.
    pub fn items(&self) -> &[Value] {
        self.index["items"].as_array().map_or(&[], Vec::as_slice)
    }

    /// The categories.
    pub fn categories(&self) -> &[Value] {
        self.index["categories"].as_array().map_or(&[], Vec::as_slice)
    }

    /// The images with their build history (empty for the built-in catalog).
    pub fn images(&self) -> &[Value] {
        self.index["images"].as_array().map_or(&[], Vec::as_slice)
    }

    pub fn source_url(&self) -> String {
        text(&self.index, "source_url")
    }

    /// The entry with `key`.
    pub fn find(&self, key: &str) -> Option<&Value> {
        self.items().iter().find(|item| item["key"] == key)
    }

    /// The entry with `key`, or the PHP service's message for an unknown key.
    pub fn find_or_fail(&self, key: &str) -> Result<&Value, String> {
        self.find(key)
            .ok_or_else(|| "That depot entry does not exist.".to_owned())
    }

    /// The category with `key`.
    pub fn category(&self, key: &str) -> Option<&Value> {
        self.categories().iter().find(|category| category["key"] == key)
    }
}

async fn latest_snapshot() -> laravel::Result<Option<DepotSnapshot>> {
    DepotSnapshot::query().order_by(DepotSnapshot::id.desc()).first().await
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

/// The entry's version (1 for entries from before versions).
pub fn version(item: &Value) -> i64 {
    item.get("version").and_then(Value::as_i64).unwrap_or(1)
}

/// The changelog entries after `from` (all of them when `from` is `None`), newest first.
pub fn changes_since(item: &Value, from: Option<i64>) -> Vec<Value> {
    item.get("changelog")
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter(|entry| from.is_none_or(|from| entry["version"].as_i64().is_some_and(|version| version > from)))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// Why an index can't be used, or `Ok` when every entry is well formed and compiles.
pub fn validate(index: &Value) -> Result<(), String> {
    if index.get("schema").and_then(Value::as_i64) != Some(SCHEMA) {
        return Err(format!(
            "The index is not in the depot format this panel reads (schema {SCHEMA})."
        ));
    }
    let categories: Vec<&str> = index["categories"]
        .as_array()
        .ok_or("The index has no categories.")?
        .iter()
        .filter_map(|category| category["key"].as_str())
        .collect();
    let items = index["items"]
        .as_array()
        .filter(|items| !items.is_empty())
        .ok_or("The index has no entries.")?;
    let mut seen = Vec::with_capacity(items.len());
    for item in items {
        let key = item["key"].as_str().unwrap_or_default();
        if !KEY.is_match(key) || seen.contains(&key) {
            return Err(format!("The index has an invalid or repeated entry key \"{key}\"."));
        }
        seen.push(key);
        if !item["version"].as_i64().is_some_and(|version| version >= 1) {
            return Err(format!("The entry \"{key}\" has no version."));
        }
        if !categories.contains(&item["category"].as_str().unwrap_or_default()) {
            return Err(format!("The entry \"{key}\" is in an unknown category."));
        }
        if !item["changelog"].is_array() {
            return Err(format!("The entry \"{key}\" has no changelog."));
        }
        if let Err(error) = cargo_definitions::compile(&build_definition(item)) {
            return Err(format!("The entry \"{key}\" is not a valid cargo: {}", error.0));
        }
    }
    if !index.get("images").is_none_or(Value::is_array) {
        return Err("The index lists its images in the wrong format.".to_owned());
    }

    Ok(())
}

/// What a check for a new index found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refresh {
    /// The index changed since the last fetch.
    Updated,
    /// The index is the one the panel had.
    Unchanged,
}

/// Fetches the index from the configured URL and keeps it when it is valid. The outcome (or the
/// error) is stored for the depot page; a failed check keeps the catalog the panel had.
pub async fn refresh() -> laravel::Result<Result<Refresh, String>> {
    let url = app_settings::current().await?.depot_index_url();
    let outcome = fetch(&url).await;
    app_settings::put(app_settings::DEPOT_CHECKED_AT_KEY, iso8601(&Timestamp::now())).await?;
    let index = match outcome {
        Ok(index) => index,
        Err(message) => {
            app_settings::put(app_settings::DEPOT_CHECK_ERROR_KEY, message.clone()).await?;
            return Ok(Err(message));
        }
    };
    app_settings::put(app_settings::DEPOT_CHECK_ERROR_KEY, "").await?;

    let body = serde_json::to_string(&index)?;
    let commit = index["commit"].as_str().map(str::to_owned);
    let generated_at = index["generated_at"]
        .as_str()
        .and_then(|at| at.parse::<Timestamp>().ok());
    if let Some(mut latest) = latest_snapshot().await?
        && latest.body == body
    {
        update!(latest {
            updated_at: Some(Timestamp::now())
        })
        .await?;
        return Ok(Ok(Refresh::Unchanged));
    }

    let snapshot = create!(DepotSnapshot {
        body: body,
        commit: commit,
        generated_at: generated_at,
    })
    .await?;
    DepotSnapshot::query()
        .filter(DepotSnapshot::id.ne(snapshot.id))
        .delete()
        .await?;
    link_installed(&Catalog::current().await?).await?;

    Ok(Ok(Refresh::Updated))
}

/// Fetches and validates the index: HTTPS only, without following redirects.
async fn fetch(url: &str) -> Result<Value, String> {
    if !url.starts_with("https://") {
        return Err("The depot index must be served over https://.".to_owned());
    }
    let response = Client::new()
        .configure_transport(|transport| transport.redirect(client::reqwest::redirect::Policy::none()))
        .request(Method::GET, url)
        .accept_json()
        .timeout(FETCH_TIMEOUT_SECONDS.seconds())
        .send()
        .await
        .map_err(|error| format!("Could not reach the depot index: {error}"))?;
    if !response.successful() {
        return Err(format!(
            "The depot index answered with HTTP {}.",
            response.status().as_u16()
        ));
    }
    if response.text().len() > MAX_INDEX_BYTES {
        return Err("The depot index is too large.".to_owned());
    }
    let index: Value = response
        .json()
        .map_err(|_| "The depot index is not valid JSON.".to_owned())?;
    validate(&index)?;

    Ok(index)
}

/// Cargo installed from the depot before versions were tracked: a cargo with an entry's slug and
/// author gets that entry, at version 1 (the only version there was). Compiling a definition drops
/// where it came from, so the author tells depot cargo from cargo imported under the same name.
pub async fn link_installed(catalog: &Catalog) -> laravel::Result<()> {
    let slugs: Vec<(String, String, String)> = catalog
        .items()
        .iter()
        .map(|item| (slug(item), text(item, "key"), text(item, "author")))
        .collect();
    let unlinked = Cargo::query()
        .filter(Cargo::depot_key.is_null())
        .filter(Cargo::slug.is_in(slugs.iter().map(|(slug, _, _)| slug.clone()).collect::<Vec<_>>()))
        .get()
        .await?;
    for mut cargo in unlinked {
        let Some((_, key, _)) = slugs
            .iter()
            .find(|(slug, _, author)| *slug == cargo.slug && *author == cargo.author)
        else {
            continue;
        };
        update!(cargo {
            depot_key: Some(key.clone()),
            depot_version: Some(1),
        })
        .await?;
    }

    Ok(())
}

/// The cargo installed from each entry, by entry key.
async fn installed_by_key() -> laravel::Result<Map<String, Value>> {
    Ok(Cargo::query()
        .filter(Cargo::depot_key.is_not_null())
        .get()
        .await?
        .into_iter()
        .filter_map(|cargo| {
            let key = cargo.depot_key.clone()?;
            Some((
                key,
                json!({ "id": cargo.id, "name": cargo.name, "version": cargo.depot_version.unwrap_or(1) }),
            ))
        })
        .collect())
}

/// The catalog's entries for the browser, with the cargo installed from each and whether it has
/// an update.
pub async fn entries(catalog: &Catalog) -> laravel::Result<Vec<Value>> {
    link_installed(catalog).await?;
    let installed = installed_by_key().await?;

    Ok(catalog
        .items()
        .iter()
        .map(|item| {
            let key = text(item, "key");
            let installed = installed.get(&key).cloned();
            let installed_version = installed.as_ref().and_then(|cargo| cargo["version"].as_i64());
            json!({
                "key": key,
                "category": text(item, "category"),
                "icon": item.get("icon").and_then(Value::as_str).unwrap_or("box"),
                "name": text(item, "name"),
                "author": text(item, "author"),
                "description": text(item, "description"),
                "slug": slug(item),
                "version": version(item),
                "changelog": item.get("changelog").cloned().unwrap_or(json!([])),
                "docker_images": item.get("docker_images").cloned().unwrap_or(json!({})),
                "docker_image_count": count(item, "docker_images"),
                "variable_count": count(item, "variables"),
                "update_available": installed_version.is_some_and(|installed| installed < version(item)),
                "pending_changes": installed_version.map_or_else(Vec::new, |installed| changes_since(item, Some(installed))),
                "installed": installed,
            })
        })
        .collect())
}

/// Where the catalog in use came from, for the browser.
pub async fn source_payload(catalog: &Catalog) -> laravel::Result<Value> {
    let settings = app_settings::current().await?;
    let (kind, commit, generated_at, fetched_at) = match catalog.source() {
        Source::BuiltIn => ("built-in", None, None, None),
        Source::Fetched {
            commit,
            generated_at,
            fetched_at,
        } => ("fetched", commit.clone(), *generated_at, *fetched_at),
    };

    Ok(json!({
        "kind": kind,
        "index_url": settings.depot_index_url(),
        "default_index_url": DEFAULT_INDEX_URL,
        "source_url": catalog.source_url(),
        "commit": commit,
        "generated_at": iso8601_opt(generated_at.as_ref()),
        "fetched_at": iso8601_opt(fetched_at.as_ref()),
        "checked_at": settings.depot_checked_at(),
        "error": settings.depot_check_error(),
    }))
}

/// The `depot` prop of the cargo page and the API's catalog: the entries, and the ids of
/// installed entries by slug.
pub async fn payload(catalog: &Catalog) -> laravel::Result<Value> {
    let entries = entries(catalog).await?;
    let slugs: Vec<String> = catalog.items().iter().map(slug).collect();
    let installed: Map<String, Value> = Cargo::query()
        .filter(Cargo::slug.is_in(slugs))
        .get()
        .await?
        .into_iter()
        .map(|cargo| (cargo.slug, Value::from(cargo.id)))
        .collect();
    let updates = entries.iter().filter(|entry| entry["update_available"] == true).count();

    Ok(json!({
        "source_url": catalog.source_url(),
        "categories": catalog.categories(),
        "items": entries,
        // An empty PHP array is a JSON list.
        "installed": if installed.is_empty() { json!([]) } else { Value::Object(installed) },
        "updates_available": updates,
    }))
}

/// The outcome of installing an entry.
#[derive(Debug)]
pub enum Install {
    Installed(Cargo),
    /// A cargo with the entry's slug exists already.
    AlreadyInstalled(Cargo),
}

/// Installs `item` as a cargo, filed under the bay for its category, unless a cargo with its slug
/// exists. The install is recorded in the history.
pub async fn install(
    catalog: &Catalog,
    item: &Value,
    user_id: Option<i64>,
) -> laravel::Result<Result<Install, DefinitionError>> {
    let compiled = match cargo_definitions::compile(&build_definition(item)) {
        Ok(compiled) => compiled,
        Err(error) => return Ok(Err(error)),
    };
    if let Some(existing) = Cargo::first_where(Cargo::slug.eq(compiled.slug.clone())).await? {
        return Ok(Ok(Install::AlreadyInstalled(existing)));
    }

    let mut cargo = compiled.create().await?;
    let category = text(item, "category");
    let bay = match catalog.category(&category) {
        Some(details) => cargo_bays::for_depot_category(&category, details).await?,
        None => None,
    };
    update!(cargo {
        cargo_bay_id: bay.map(|bay| bay.id),
        depot_key: Some(text(item, "key")),
        depot_version: Some(version(item)),
    })
    .await?;
    record(&cargo, user_id, "installed", None, item).await?;

    Ok(Ok(Install::Installed(cargo)))
}

/// The outcome of updating a cargo from the depot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update {
    Updated {
        from: i64,
        to: i64,
    },
    UpToDate,
    /// The cargo wasn't installed from the depot, or its entry is gone.
    NotInDepot,
}

/// Brings `cargo` up to its entry's latest version: the startup command, images, configuration,
/// install script and variable definitions change; the name, slug, bay and privileged flag stay,
/// and servers keep their variable values.
pub async fn update_cargo(
    catalog: &Catalog,
    cargo: &mut Cargo,
    user_id: Option<i64>,
) -> laravel::Result<Result<Update, DefinitionError>> {
    let Some(item) = cargo.depot_key.as_deref().and_then(|key| catalog.find(key)) else {
        return Ok(Ok(Update::NotInDepot));
    };
    let from = cargo.depot_version.unwrap_or(1);
    let to = version(item);
    if to <= from {
        return Ok(Ok(Update::UpToDate));
    }

    let mut definition = build_definition(item);
    definition["name"] = Value::String(cargo.name.clone());
    let mut compiled = match cargo_definitions::compile(&definition) {
        Ok(compiled) => compiled,
        Err(error) => return Ok(Err(error)),
    };
    compiled.slug.clone_from(&cargo.slug);
    let privileged = cargo.requires_privileged;
    compiled.update(cargo, privileged).await?;
    update!(cargo {
        depot_version: Some(to)
    })
    .await?;
    record(cargo, user_id, "updated", Some(from), item).await?;

    Ok(Ok(Update::Updated { from, to }))
}

/// Installed cargo whose entry has a newer version.
pub async fn outdated(catalog: &Catalog) -> laravel::Result<Vec<Cargo>> {
    link_installed(catalog).await?;
    Ok(Cargo::query()
        .filter(Cargo::depot_key.is_not_null())
        .order_by(Cargo::name.asc())
        .get()
        .await?
        .into_iter()
        .filter(|cargo| {
            cargo
                .depot_key
                .as_deref()
                .and_then(|key| catalog.find(key))
                .is_some_and(|item| version(item) > cargo.depot_version.unwrap_or(1))
        })
        .collect())
}

async fn record(
    cargo: &Cargo,
    user_id: Option<i64>,
    action: &str,
    from: Option<i64>,
    item: &Value,
) -> laravel::Result<()> {
    create!(DepotUpdate {
        cargo_id: Some(cargo.id),
        user_id: user_id,
        cargo_name: cargo.name.clone(),
        depot_key: text(item, "key"),
        action: action,
        from_version: from,
        to_version: version(item),
        changes: Value::Array(changes_since(item, from)),
    })
    .await?;

    Ok(())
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

    fn built_in() -> Catalog {
        Catalog::built_in()
    }

    fn script(key: &str) -> String {
        text(built_in().find(key).expect("the entry should exist"), "install_script")
    }

    #[test]
    fn every_entry_compiles_into_an_unprivileged_cargo() {
        assert_eq!(built_in().items().len(), 20);
        assert_eq!(validate(&BUILT_IN), Ok(()));
        for item in built_in().items() {
            let cargo = compile(&build_definition(item)).expect("depot entries compile");
            assert_eq!(cargo.slug, slug(item));
            assert_eq!(cargo.source_type, "native");
            assert!(cargo.install_script.starts_with("#!/bin/bash"), "{}", cargo.name);
            assert!(!cargo.cargofile.contains("requires_privileged"));
        }
        assert_eq!(slug(built_in().find("game-garrysmod").unwrap()), "garrys-mod");
        assert_eq!(
            built_in().find_or_fail("nope").unwrap_err(),
            "That depot entry does not exist."
        );
    }

    #[test]
    fn changes_since_lists_newer_releases_newest_first() {
        let item = json!({
            "version": 3,
            "changelog": [
                { "version": 3, "date": "2026-12-20", "changes": ["c"] },
                { "version": 2, "date": "2026-12-10", "changes": ["b"] },
                { "version": 1, "date": "2026-12-04", "changes": ["a"] },
            ],
        });
        let versions = |from| -> Vec<i64> {
            changes_since(&item, from)
                .iter()
                .filter_map(|entry| entry["version"].as_i64())
                .collect()
        };
        assert_eq!(versions(None), [3, 2, 1]);
        assert_eq!(versions(Some(1)), [3, 2]);
        assert_eq!(versions(Some(2)), [3]);
        assert!(versions(Some(3)).is_empty());
        assert_eq!(version(&item), 3);
        assert_eq!(version(&json!({})), 1);
    }

    #[test]
    fn only_well_formed_indexes_are_used() {
        let valid = BUILT_IN.clone();
        assert_eq!(validate(&valid), Ok(()));

        let broken = |change: &dyn Fn(&mut Value)| {
            let mut index = valid.clone();
            change(&mut index);
            validate(&index).expect_err("the index should be refused")
        };
        assert!(broken(&|index| index["schema"] = json!(2)).contains("schema 1"));
        assert!(broken(&|index| index["categories"] = json!(null)).contains("no categories"));
        assert!(broken(&|index| index["items"] = json!([])).contains("no entries"));
        assert!(broken(&|index| index["items"][0]["key"] = json!("Bad Key")).contains("invalid or repeated"));
        assert!(broken(&|index| index["items"][1]["key"] = index["items"][0]["key"].clone()).contains("repeated"));
        assert!(broken(&|index| index["items"][0]["version"] = json!(0)).contains("no version"));
        assert!(broken(&|index| index["items"][0]["category"] = json!("other")).contains("unknown category"));
        assert!(broken(&|index| index["items"][0]["changelog"] = json!(null)).contains("no changelog"));
        assert!(broken(&|index| index["items"][0]["startup"] = json!("")).contains("not a valid cargo"));
        assert!(broken(&|index| index["images"] = json!({})).contains("wrong format"));

        let mut without_images = valid;
        without_images.as_object_mut().unwrap().remove("images");
        assert_eq!(validate(&without_images), Ok(()));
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
            assert!(built_in().find(key).is_some(), "{key} is missing");
        }
        let catalog = built_in();
        let categories: Vec<&str> = catalog
            .categories()
            .iter()
            .filter_map(|category| category["key"].as_str())
            .collect();
        for item in built_in().items() {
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
        for item in built_in().items() {
            let images = item["docker_images"].as_object().expect("docker_images is a map");
            assert!(!images.is_empty(), "{}", text(item, "key"));
            for tag in images.values() {
                assert!(image.is_match(tag.as_str().unwrap()), "{tag}");
            }
        }
        let images = |key: &str| {
            built_in().find(key).unwrap()["docker_images"]
                .as_object()
                .unwrap()
                .clone()
        };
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
        let catalog = built_in();
        let forge = catalog.find("minecraft-forge").unwrap();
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
        for item in built_in().items() {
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
