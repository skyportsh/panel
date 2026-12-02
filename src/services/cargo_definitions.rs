//! `CargoDefinitionService`: turns `.cargofile` JSON, Pterodactyl egg exports and depot entries
//! into the columns of a [`Cargo`].
//!
//! The definition is normalized the way the PHP service did it, with PHP's casts: strings are
//! `(string)` casts, flags are `(bool)` casts, and a list of values is a PHP array, which JSON
//! writes as a list when its keys are `0..n` and as an object otherwise. A definition can never
//! ask for a privileged install container (25ad9e1): only the admin's explicit
//! `requires_privileged` control sets that.

use laravel::str::Str;
use serde_json::{Map, Value, json};

use crate::models::Cargo;
use crate::support::time::iso8601;

/// The `meta.version` of a Skyport cargofile.
pub const VERSION: &str = "SPDL_v1";

/// A definition that can't become a cargo (the PHP service's `InvalidArgumentException`). Its
/// text is the validation message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinitionError(pub String);

impl DefinitionError {
    fn new(message: &str) -> Self {
        Self(message.to_owned())
    }
}

/// The columns of a cargo compiled from a definition (`CargoDefinitionService::compile`).
#[derive(Debug, Clone, PartialEq)]
pub struct CompiledCargo {
    pub name: String,
    pub slug: String,
    pub author: String,
    pub description: String,
    pub features: Value,
    pub docker_images: Value,
    pub file_denylist: Value,
    pub file_hidden_list: Value,
    pub startup_command: String,
    pub config_files: String,
    pub config_startup: String,
    pub config_logs: String,
    pub config_stop: String,
    pub install_script: String,
    pub install_container: String,
    pub install_entrypoint: String,
    pub variables: Value,
    pub cargofile: String,
    pub definition: Value,
    pub source_type: String,
}

impl CompiledCargo {
    /// Creates the cargo, never privileged.
    pub async fn create(self) -> laravel::Result<Cargo> {
        laravel::model::create!(Cargo {
            name: self.name,
            slug: self.slug,
            author: self.author,
            description: Some(self.description),
            features: Some(self.features),
            docker_images: Some(self.docker_images),
            file_denylist: Some(self.file_denylist),
            file_hidden_list: Some(self.file_hidden_list),
            startup_command: Some(self.startup_command),
            config_files: Some(self.config_files),
            config_startup: Some(self.config_startup),
            config_logs: Some(self.config_logs),
            config_stop: Some(self.config_stop),
            install_script: Some(self.install_script),
            install_container: Some(self.install_container),
            install_entrypoint: Some(self.install_entrypoint),
            requires_privileged: false,
            variables: Some(self.variables),
            cargofile: self.cargofile,
            definition: self.definition,
            source_type: self.source_type,
        })
        .await
    }

    /// Replaces the cargo's definition columns and sets its privileged flag.
    pub async fn update(self, cargo: &mut Cargo, requires_privileged: bool) -> laravel::Result<()> {
        laravel::model::update!(cargo {
            name: self.name,
            slug: self.slug,
            author: self.author,
            description: Some(self.description),
            features: Some(self.features),
            docker_images: Some(self.docker_images),
            file_denylist: Some(self.file_denylist),
            file_hidden_list: Some(self.file_hidden_list),
            startup_command: Some(self.startup_command),
            config_files: Some(self.config_files),
            config_startup: Some(self.config_startup),
            config_logs: Some(self.config_logs),
            config_stop: Some(self.config_stop),
            install_script: Some(self.install_script),
            install_container: Some(self.install_container),
            install_entrypoint: Some(self.install_entrypoint),
            requires_privileged: requires_privileged,
            variables: Some(self.variables),
            cargofile: self.cargofile,
            definition: self.definition,
            source_type: self.source_type,
        })
        .await
    }
}

/// The definition of a new cargo made from the admin's create form.
pub fn starter(name: &str, author: &str, description: Option<&str>, startup: &str) -> Result<Value, DefinitionError> {
    normalize(
        &json!({
            "_comment": "Skyport cargo definition file",
            "meta": { "version": VERSION, "source": "skyport", "update_url": null },
            "exported_at": now(),
            "name": name,
            "author": author,
            "description": description.unwrap_or_default(),
            "features": [],
            "docker_images": { "Default": "ghcr.io/skyportsh/yolks:latest" },
            "file_denylist": [],
            "file_hidden_list": [],
            "startup": startup,
            "config": { "files": "{}", "startup": "{}", "logs": "{}", "stop": "stop" },
            "scripts": {
                "installation": {
                    "script": format!(
                        "#!/bin/bash\n# Installation script for {name}\ncd /mnt/server\necho \"Add your installation steps here\""
                    ),
                    "container": "ghcr.io/skyportsh/installers:ubuntu",
                    "entrypoint": "bash",
                },
            },
            "variables": [],
        }),
        "native",
    )
}

/// Compiles an imported `.cargofile` or Pterodactyl egg export (`meta.version` `PTDL_*`).
pub fn parse_import(content: &str) -> Result<CompiledCargo, DefinitionError> {
    let decoded = decode(content).ok_or_else(|| DefinitionError::new("The import file must be valid JSON."))?;
    let version = match arr_get(&decoded, "meta.version") {
        Some(value) => php_string(value)?,
        None => String::new(),
    };

    let definition = if version.starts_with("PTDL_") {
        normalize(&decoded, "pterodactyl")?
    } else if version == VERSION {
        normalize(&decoded, "native")?
    } else {
        return Err(DefinitionError::new(
            "Unsupported cargo format. Import a .cargofile or a Pterodactyl egg export.",
        ));
    };

    compile(&definition)
}

/// Compiles the cargofile an admin edited.
pub fn parse_cargofile(content: &str) -> Result<CompiledCargo, DefinitionError> {
    let decoded = decode(content).ok_or_else(|| DefinitionError::new("The cargofile must be valid JSON."))?;

    compile(&normalize(&decoded, "native")?)
}

/// Normalizes `definition` once more and derives the cargo's columns from it.
pub fn compile(definition: &Value) -> Result<CompiledCargo, DefinitionError> {
    let source = if arr_get(definition, "meta.source_format") == Some(&Value::from("pterodactyl")) {
        "pterodactyl"
    } else {
        "native"
    };
    let normalized = normalize(definition, source)?;
    let text = |path: &str| -> String {
        arr_get(&normalized, path)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let name = text("name");

    Ok(CompiledCargo {
        slug: Str::slug(name.as_str()),
        author: text("author"),
        description: text("description"),
        features: normalized["features"].clone(),
        docker_images: normalized["docker_images"].clone(),
        file_denylist: normalized["file_denylist"].clone(),
        file_hidden_list: normalized["file_hidden_list"].clone(),
        startup_command: text("startup"),
        config_files: text("config.files"),
        config_startup: text("config.startup"),
        config_logs: text("config.logs"),
        config_stop: text("config.stop"),
        install_script: text("scripts.installation.script"),
        install_container: text("scripts.installation.container"),
        install_entrypoint: text("scripts.installation.entrypoint"),
        variables: normalized["variables"].clone(),
        cargofile: serialize(&normalized),
        source_type: source.to_owned(),
        name,
        definition: normalized,
    })
}

/// The definition as a `.cargofile`: PHP's `JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES |
/// JSON_UNESCAPED_UNICODE`, with four-space indents and U+2028/U+2029 still escaped.
pub fn serialize(definition: &Value) -> String {
    use serde::Serialize;

    let mut buffer = Vec::new();
    let mut serializer =
        serde_json::Serializer::with_formatter(&mut buffer, serde_json::ser::PrettyFormatter::with_indent(b"    "));
    definition
        .serialize(&mut serializer)
        .expect("a JSON value always serializes");

    String::from_utf8(buffer)
        .expect("serde_json writes UTF-8")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// `json_decode($content, true)` when it gives an array: a JSON object or list.
fn decode(content: &str) -> Option<Value> {
    serde_json::from_str::<Value>(content)
        .ok()
        .filter(|value| value.is_object() || value.is_array())
}

fn now() -> String {
    // The wall clock, not `laravel::now()`, so definitions also compile outside a request.
    iso8601(&laravel::time::Timestamp::now())
}

/// `normalizeDefinition`: the definition with PHP's defaults and casts, and nothing else (so no
/// `requires_privileged`).
fn normalize(definition: &Value, source: &str) -> Result<Value, DefinitionError> {
    let string_or = |path: &str, default: &str| -> Result<String, DefinitionError> {
        arr_get(definition, path).map_or_else(|| Ok(default.to_owned()), php_string)
    };

    let name = string_or("name", "")?.trim().to_owned();
    let author = string_or("author", "")?.trim().to_owned();
    let description = string_or("description", "")?;
    let startup = string_or("startup", "")?;

    if name.is_empty() {
        return Err(DefinitionError::new("Cargo name is required."));
    }
    if author.is_empty() {
        return Err(DefinitionError::new("Cargo author is required."));
    }
    if startup.is_empty() {
        return Err(DefinitionError::new("Cargo startup command is required."));
    }

    let empty = Value::Array(Vec::new());
    let list = |key: &str| arr_get(definition, key).unwrap_or(&empty);
    let (docker_images, features, file_denylist, file_hidden_list, variables) = (
        list("docker_images"),
        list("features"),
        list("file_denylist"),
        list("file_hidden_list"),
        list("variables"),
    );
    if ![docker_images, features, file_denylist, file_hidden_list, variables]
        .iter()
        .all(|value| is_php_array(value))
    {
        return Err(DefinitionError::new(
            "Cargo docker images, features, file denylist, file hidden list, and variables must be arrays.",
        ));
    }

    let exported_at = match arr_get(definition, "exported_at") {
        Some(value) => php_string(value)?,
        None => now(),
    };

    Ok(json!({
        "_comment": "DO NOT EDIT: FILE GENERATED AUTOMATICALLY BY SKYPORT PANEL - SKYPORT.SH",
        "meta": {
            "version": VERSION,
            "source": "skyport",
            "source_format": source,
            "update_url": arr_get(definition, "meta.update_url").cloned().unwrap_or(Value::Null),
        },
        "exported_at": exported_at,
        "name": name,
        "author": author,
        "description": description,
        "features": string_list(features)?,
        "docker_images": php_array(
            php_entries(docker_images)
                .into_iter()
                .map(|(label, image)| Ok((label, Value::String(php_string(image)?))))
                .collect::<Result<Vec<_>, DefinitionError>>()?,
        ),
        "file_denylist": string_list(file_denylist)?,
        "file_hidden_list": string_list(file_hidden_list)?,
        "startup": startup,
        "config": {
            "files": string_or("config.files", "{}")?,
            "startup": string_or("config.startup", "{}")?,
            "logs": string_or("config.logs", "{}")?,
            "stop": string_or("config.stop", "stop")?,
        },
        "scripts": {
            "installation": {
                "script": string_or("scripts.installation.script", "")?,
                "container": string_or("scripts.installation.container", "")?,
                "entrypoint": string_or("scripts.installation.entrypoint", "")?,
            },
        },
        "variables": php_values(variables)
            .into_iter()
            .map(normalize_variable)
            .collect::<Result<Vec<_>, _>>()?,
    }))
}

fn normalize_variable(variable: &Value) -> Result<Value, DefinitionError> {
    let string_or = |key: &str, default: &str| -> Result<String, DefinitionError> {
        arr_get(variable, key).map_or_else(|| Ok(default.to_owned()), php_string)
    };
    let flag = |key: &str| arr_get(variable, key).is_some_and(php_bool);

    Ok(json!({
        "name": string_or("name", "")?,
        "description": string_or("description", "")?,
        "env_variable": string_or("env_variable", "")?,
        "default_value": string_or("default_value", "")?,
        "user_viewable": flag("user_viewable"),
        "user_editable": flag("user_editable"),
        "rules": string_or("rules", "nullable|string")?,
        "field_type": string_or("field_type", "text")?,
    }))
}

/// `array_values(array_map('strval', $values))`.
fn string_list(values: &Value) -> Result<Value, DefinitionError> {
    Ok(Value::Array(
        php_values(values)
            .into_iter()
            .map(|value| php_string(value).map(Value::String))
            .collect::<Result<_, _>>()?,
    ))
}

/// `Arr::get($value, $path)`: the literal key first, then the dotted path. `None` when a step is
/// missing or not an array; a present `null` is `Some(Null)`, as in PHP.
pub(crate) fn arr_get<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    if let Some(found) = php_key(value, path) {
        return Some(found);
    }

    path.split('.')
        .try_fold(value, |current, segment| php_key(current, segment))
}

fn php_key<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => map.get(key),
        Value::Array(items) => key
            .parse::<usize>()
            .ok()
            .filter(|index| index.to_string() == key)
            .and_then(|index| items.get(index)),
        _ => None,
    }
}

/// `is_array()` on decoded JSON: objects and lists.
fn is_php_array(value: &Value) -> bool {
    value.is_object() || value.is_array()
}

/// The values of a PHP array, in order.
fn php_values(value: &Value) -> Vec<&Value> {
    match value {
        Value::Object(map) => map.values().collect(),
        Value::Array(items) => items.iter().collect(),
        _ => Vec::new(),
    }
}

/// The keys and values of a PHP array, in order; a list's keys are its indexes.
fn php_entries(value: &Value) -> Vec<(String, &Value)> {
    match value {
        Value::Object(map) => map.iter().map(|(key, value)| (key.clone(), value)).collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(index, value)| (index.to_string(), value))
            .collect(),
        _ => Vec::new(),
    }
}

/// How `json_encode` writes a PHP array: a list when its keys are `0..n` in order (which is how
/// PHP stores the numeric-string keys of a decoded object), an object otherwise.
pub(crate) fn php_array(entries: Vec<(String, Value)>) -> Value {
    let sequential = entries
        .iter()
        .enumerate()
        .all(|(index, (key, _))| *key == index.to_string());
    if sequential {
        Value::Array(entries.into_iter().map(|(_, value)| value).collect())
    } else {
        Value::Object(entries.into_iter().collect::<Map<_, _>>())
    }
}

/// PHP's `(string)` cast. PHP turns an array into `"Array"` with a warning, which Laravel
/// raises; here it's a definition error.
pub(crate) fn php_string(value: &Value) -> Result<String, DefinitionError> {
    Ok(match value {
        Value::Null => String::new(),
        Value::Bool(true) => "1".to_owned(),
        Value::Bool(false) => String::new(),
        Value::String(text) => text.clone(),
        Value::Number(number) => match (number.as_i64(), number.as_u64(), number.as_f64()) {
            (Some(integer), _, _) => integer.to_string(),
            (None, Some(integer), _) => integer.to_string(),
            (None, None, Some(float)) => php_float(float),
            _ => number.to_string(),
        },
        Value::Array(_) | Value::Object(_) => {
            return Err(DefinitionError::new(
                "Cargo text fields must be text, not lists or objects.",
            ));
        }
    })
}

fn php_float(float: f64) -> String {
    if float.fract() == 0.0 && float.abs() < 1e15 {
        format!("{float:.0}")
    } else {
        float.to_string()
    }
}

/// PHP's `(bool)` cast.
pub(crate) fn php_bool(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|number| number != 0.0),
        Value::String(text) => !(text.is_empty() || text == "0"),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn egg() -> Value {
        json!({
            "meta": { "version": "PTDL_v2", "update_url": null },
            "exported_at": "2026-03-27T14:32:59+01:00",
            "name": " Paper ",
            "author": "parker@pterodactyl.io",
            "features": ["eula", 7, true],
            "docker_images": { "Java 21": "ghcr.io/ptero-eggs/yolks:java_21" },
            "file_denylist": { "a": "server.properties" },
            "startup": "java -jar {{SERVER_JARFILE}}",
            "config": { "startup": "{\"done\":\")! For help, type \"}" },
            "scripts": { "installation": { "script": "#!/bin/ash", "requires_privileged": true } },
            "variables": [
                { "name": "Jar", "env_variable": "SERVER_JARFILE", "user_viewable": 1, "user_editable": "0" },
                "not an array",
            ],
        })
    }

    #[test]
    fn imports_eggs_with_php_casts_and_never_privileged() {
        let cargo = parse_import(&egg().to_string()).unwrap();

        assert_eq!(cargo.name, "Paper");
        assert_eq!(cargo.slug, "paper");
        assert_eq!(cargo.source_type, "pterodactyl");
        assert_eq!(cargo.definition["meta"]["source_format"], "pterodactyl");
        assert_eq!(cargo.definition["exported_at"], "2026-03-27T14:32:59+01:00");
        assert_eq!(cargo.features, json!(["eula", "7", "1"]));
        assert_eq!(cargo.file_denylist, json!(["server.properties"]));
        assert_eq!(cargo.file_hidden_list, json!([]));
        assert_eq!(cargo.config_files, "{}");
        assert_eq!(cargo.config_stop, "stop");
        assert_eq!(cargo.config_startup, "{\"done\":\")! For help, type \"}");
        assert_eq!(cargo.install_entrypoint, "");
        assert_eq!(cargo.variables[0]["user_viewable"], true);
        assert_eq!(cargo.variables[0]["user_editable"], false);
        assert_eq!(cargo.variables[0]["rules"], "nullable|string");
        assert_eq!(cargo.variables[1]["name"], "");
        assert!(
            cargo.definition["scripts"]["installation"]
                .get("requires_privileged")
                .is_none()
        );
        assert!(!cargo.cargofile.contains("requires_privileged"));
    }

    #[test]
    fn keeps_the_definitions_key_order_and_php_pretty_print() {
        let cargo = parse_import(&egg().to_string()).unwrap();
        let keys: Vec<&String> = cargo.definition.as_object().unwrap().keys().collect();
        assert_eq!(keys[..3], ["_comment", "meta", "exported_at"]);

        assert!(cargo.cargofile.starts_with("{\n    \"_comment\": \"DO NOT EDIT"));
        assert!(
            cargo.cargofile.contains("\"yolks:java_21\"")
                || cargo.cargofile.contains("ghcr.io/ptero-eggs/yolks:java_21")
        );
        assert!(cargo.cargofile.contains("\"file_hidden_list\": [],"));
        assert_eq!(
            serialize(&json!({ "a": "x\u{2028}é/" })),
            "{\n    \"a\": \"x\\u2028é/\"\n}"
        );
    }

    #[test]
    fn rejects_bad_imports() {
        let error = |content: &str| parse_import(content).unwrap_err().0;

        assert_eq!(error("nope"), "The import file must be valid JSON.");
        assert_eq!(error("\"text\""), "The import file must be valid JSON.");
        assert_eq!(
            error(r#"{"meta":{"version":"other"}}"#),
            "Unsupported cargo format. Import a .cargofile or a Pterodactyl egg export."
        );
        assert_eq!(
            error("[]"),
            "Unsupported cargo format. Import a .cargofile or a Pterodactyl egg export."
        );

        let mut missing = egg();
        missing["name"] = json!("  ");
        assert_eq!(error(&missing.to_string()), "Cargo name is required.");
        missing["name"] = json!("Paper");
        missing["author"] = Value::Null;
        assert_eq!(error(&missing.to_string()), "Cargo author is required.");
        missing["author"] = json!("me");
        missing["startup"] = json!("");
        assert_eq!(error(&missing.to_string()), "Cargo startup command is required.");
        missing["startup"] = json!("./start");
        missing["variables"] = json!("all of them");
        assert_eq!(
            error(&missing.to_string()),
            "Cargo docker images, features, file denylist, file hidden list, and variables must be arrays."
        );
        missing["variables"] = json!([]);
        missing["description"] = json!(["nested"]);
        assert_eq!(
            error(&missing.to_string()),
            "Cargo text fields must be text, not lists or objects."
        );

        assert_eq!(parse_cargofile("[").unwrap_err().0, "The cargofile must be valid JSON.");
    }

    #[test]
    fn native_cargofiles_round_trip() {
        let definition = starter("Paper", "hello@skyport.sh", None, "java -jar server.jar").unwrap();
        let cargo = parse_cargofile(&serialize(&definition)).unwrap();

        assert_eq!(cargo.source_type, "native");
        assert_eq!(cargo.definition["meta"]["version"], VERSION);
        assert_eq!(cargo.definition["meta"]["source"], "skyport");
        assert_eq!(
            cargo.docker_images,
            json!({ "Default": "ghcr.io/skyportsh/yolks:latest" })
        );
        assert_eq!(cargo.install_container, "ghcr.io/skyportsh/installers:ubuntu");
        assert!(cargo.install_script.contains("# Installation script for Paper"));
        assert_eq!(cargo.description, "");
        assert_eq!(compile(&cargo.definition).unwrap(), cargo);
    }

    #[test]
    fn php_arrays_and_casts() {
        assert_eq!(
            php_array(vec![("0".into(), json!("a")), ("1".into(), json!("b"))]),
            json!(["a", "b"])
        );
        assert_eq!(php_array(vec![("1".into(), json!("a"))]), json!({ "1": "a" }));
        assert_eq!(php_array(Vec::new()), json!([]));
        assert_eq!(php_string(&json!(1.0)).unwrap(), "1");
        assert_eq!(php_string(&json!(1.5)).unwrap(), "1.5");
        assert_eq!(php_string(&json!(false)).unwrap(), "");
        assert_eq!(php_string(&Value::Null).unwrap(), "");
        assert!(php_bool(&json!("1")));
        assert!(!php_bool(&json!("0")));
        assert!(!php_bool(&json!(0)));
        assert!(!php_bool(&json!([])));
        assert!(php_bool(&json!({ "a": 1 })));
        assert_eq!(arr_get(&json!({ "a.b": 1, "a": { "b": 2 } }), "a.b"), Some(&json!(1)));
        assert_eq!(arr_get(&json!({ "a": { "b": 2 } }), "a.b"), Some(&json!(2)));
        assert_eq!(arr_get(&json!({ "a": "text" }), "a.b"), None);
        assert_eq!(arr_get(&json!({ "a": [5, 6] }), "a.1"), Some(&json!(6)));
    }
}
