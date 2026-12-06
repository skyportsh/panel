//! `ServerVariables`: validating and storing a server's values for its cargo's variables.
//!
//! A cargo variable carries Laravel's pipe-separated rule string (`required|string|max:20`). The
//! rules here are the ones cargo variables use; PHP validated with any rule Laravel knows, so a
//! rule not listed in [`check`] is ignored (and logged) instead of enforced.

use regex::Regex;
use serde_json::{Map, Value};

use crate::models::Cargo;
use crate::services::cargo_definitions::php_string;

/// The cargo's variables by `env_variable`, for those whose key is a valid environment name.
pub fn definitions(cargo: &Cargo) -> Vec<(String, &Value)> {
    let valid_key = Regex::new(r"^[A-Za-z_]\w*$").expect("the key pattern is valid");
    let Some(Value::Array(variables)) = &cargo.variables else {
        return Vec::new();
    };

    let mut definitions: Vec<(String, &Value)> = Vec::new();
    for variable in variables {
        let key = variable.get("env_variable").and_then(Value::as_str).unwrap_or_default();
        if !valid_key.is_match(key) {
            continue;
        }
        // `keyBy` keeps the last variable with a key.
        definitions.retain(|(existing, _)| existing != key);
        definitions.push((key.to_owned(), variable));
    }

    definitions
}

/// The values that differ from the variables' defaults (`ServerVariables::overrides`); keys
/// that aren't the cargo's variables are dropped.
pub fn overrides(cargo: &Cargo, values: &Map<String, Value>) -> Map<String, Value> {
    let mut overrides = Map::new();
    for (key, variable) in definitions(cargo) {
        let Some(value) = values.get(&key) else {
            continue;
        };
        let value = php_string(value).unwrap_or_default();
        let default = variable
            .get("default_value")
            .map(|value| php_string(value).unwrap_or_default())
            .unwrap_or_default();
        if value != default {
            overrides.insert(key, Value::String(value));
        }
    }

    overrides
}

/// A definition's flag (`user_viewable`, `user_editable`), stored as a bool or PHP-style.
fn flag(variable: &Value, key: &str) -> bool {
    variable
        .get(key)
        .is_some_and(crate::services::cargo_definitions::php_bool)
}

fn text(variable: &Value, key: &str) -> String {
    variable
        .get(key)
        .map(|value| php_string(value).unwrap_or_default())
        .unwrap_or_default()
}

/// The variables a server's users may see, with the server's current values: those the cargo
/// marks `user_viewable`. Editing also needs `user_editable`.
pub fn for_users(cargo: &Cargo, values: Option<&Value>) -> Vec<Value> {
    let values = match values {
        Some(Value::Object(values)) => Some(values),
        _ => None,
    };
    definitions(cargo)
        .into_iter()
        .filter(|(_, variable)| flag(variable, "user_viewable"))
        .map(|(key, variable)| {
            let default = text(variable, "default_value");
            let value = values
                .and_then(|values| values.get(&key))
                .map(|value| php_string(value).unwrap_or_default())
                .unwrap_or_else(|| default.clone());
            serde_json::json!({
                "env_variable": key,
                "name": text(variable, "name"),
                "description": text(variable, "description"),
                "default_value": default,
                "value": value,
                "rules": text(variable, "rules"),
                "editable": flag(variable, "user_editable"),
            })
        })
        .collect()
}

/// Whether users may change the variable `key`: the cargo marks it both viewable and editable.
pub fn user_may_edit(cargo: &Cargo, key: &str) -> bool {
    definitions(cargo)
        .into_iter()
        .any(|(name, variable)| name == key && flag(variable, "user_viewable") && flag(variable, "user_editable"))
}

/// Validates the submitted `variables` against the cargo's rules, adding failures to `errors`
/// under `variables.{KEY}` (or `variables` when it isn't an array).
pub fn validate(cargo: &Cargo, variables: Option<&Value>, errors: &mut laravel::validation::InvalidInput) {
    let values = match variables {
        None | Some(Value::Null) => return,
        Some(Value::Object(values)) => values.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .enumerate()
            .map(|(index, value)| (index.to_string(), value.clone()))
            .collect(),
        Some(_) => {
            errors.add("variables", "The variables field must be an array.");
            return;
        }
    };

    for (key, variable) in definitions(cargo) {
        // `sometimes`: only submitted variables are checked.
        let Some(value) = values.get(&key) else {
            continue;
        };
        let name = variable
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .unwrap_or(&key)
            .to_owned();
        let rules = parse_rules(variable.get("rules").and_then(Value::as_str).unwrap_or_default());
        for message in check(&rules, value, &name) {
            errors.add(format!("variables.{key}"), message);
        }
    }
}

/// Splits a pipe-separated rule string without breaking regular expressions that contain pipes.
pub fn parse_rules(rules: &str) -> Vec<String> {
    let complete = Regex::new(r"(?s)^(?:not_)?regex:(.).*").expect("the pattern is valid");
    let mut parsed = Vec::new();
    let mut pending: Option<String> = None;

    for segment in rules.split('|') {
        let rule = match pending.take() {
            Some(pending) => format!("{pending}|{segment}"),
            None => segment.trim().to_owned(),
        };
        if (rule.starts_with("regex:") || rule.starts_with("not_regex:")) && !regex_is_closed(&rule, &complete) {
            pending = Some(rule);
            continue;
        }
        if !rule.is_empty() {
            parsed.push(rule);
        }
    }

    parsed
}

/// Whether a `regex:` rule ends with its delimiter and flags (`/^a|b$/i`).
fn regex_is_closed(rule: &str, complete: &Regex) -> bool {
    if !complete.is_match(rule) {
        return false;
    }
    let pattern = rule.split_once(':').map_or("", |(_, pattern)| pattern);
    let Some(delimiter) = pattern.chars().next() else {
        return false;
    };
    let body = &pattern[delimiter.len_utf8()..];
    body.trim_end_matches(|c: char| c.is_ascii_alphabetic())
        .ends_with(delimiter)
}

/// A PCRE pattern with delimiters (`/^\d+$/i`) as a Rust regex.
///
/// [`parse_rules`] keeps a pattern only when it ends with its opening delimiter, as PHP's parser
/// does, so bracket pairs such as `(^a+$)` never reach this.
fn php_regex(pattern: &str) -> Option<Regex> {
    let delimiter = pattern.chars().next()?;
    let body = &pattern[delimiter.len_utf8()..];
    let end = body.rfind(delimiter)?;
    let flags: String = body[end + delimiter.len_utf8()..]
        .chars()
        .filter(|flag| matches!(flag, 'i' | 'm' | 's' | 'x' | 'u'))
        .filter(|flag| *flag != 'u')
        .collect();
    let body = &body[..end];
    let source = if flags.is_empty() {
        body.to_owned()
    } else {
        format!("(?{flags}){body}")
    };

    Regex::new(&source).ok()
}

/// The messages of the rules `value` fails, in Laravel's wording.
fn check(rules: &[String], value: &Value, attribute: &str) -> Vec<String> {
    let text = match value {
        Value::Null => None,
        other => php_string(other).ok(),
    };
    let blank = text.as_deref().is_none_or(|text| text.trim().is_empty());
    let has = |name: &str| rules.iter().any(|rule| rule == name);
    let numeric_rules = has("integer") || has("numeric");

    if blank {
        return if has("required") {
            vec![format!("The {attribute} field is required.")]
        } else {
            Vec::new()
        };
    }
    let text = text.unwrap_or_default();
    let number: Option<f64> = text.trim().parse().ok();
    let size = if numeric_rules {
        number.unwrap_or(0.0)
    } else {
        f64::from(u32::try_from(text.chars().count()).unwrap_or(u32::MAX))
    };
    let unit = if numeric_rules { "" } else { " characters" };

    let mut messages = Vec::new();
    for rule in rules {
        let (name, parameter) = rule.split_once(':').unwrap_or((rule.as_str(), ""));
        let parameters: Vec<&str> = parameter.split(',').collect();
        let limit = |index: usize| parameters.get(index).and_then(|value| value.trim().parse::<f64>().ok());
        let failed = match name {
            "required" | "nullable" | "sometimes" | "bail" => None,
            "string" => (!value.is_string()).then(|| format!("The {attribute} field must be a string.")),
            "integer" => text
                .trim()
                .parse::<i64>()
                .is_err()
                .then(|| format!("The {attribute} field must be an integer.")),
            "numeric" => number
                .is_none()
                .then(|| format!("The {attribute} field must be a number.")),
            "boolean" => (!matches!(text.as_str(), "1" | "0" | "true" | "false"))
                .then(|| format!("The {attribute} field must be true or false.")),
            "alpha" => (!text.chars().all(char::is_alphabetic))
                .then(|| format!("The {attribute} field must only contain letters.")),
            "alpha_num" => (!text.chars().all(char::is_alphanumeric))
                .then(|| format!("The {attribute} field must only contain letters and numbers.")),
            "alpha_dash" => (!text.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_'))
                .then(|| format!("The {attribute} field must only contain letters, numbers, dashes, and underscores.")),
            "max" => limit(0)
                .filter(|max| size > *max)
                .map(|_| format!("The {attribute} field must not be greater than {}{unit}.", parameter)),
            "min" => limit(0)
                .filter(|min| size < *min)
                .map(|_| format!("The {attribute} field must be at least {}{unit}.", parameter)),
            "between" => match (limit(0), limit(1)) {
                (Some(min), Some(max)) if size < min || size > max => Some(format!(
                    "The {attribute} field must be between {} and {}{unit}.",
                    parameters[0].trim(),
                    parameters[1].trim()
                )),
                _ => None,
            },
            "size" => limit(0)
                .filter(|expected| (size - expected).abs() > f64::EPSILON)
                .map(|_| format!("The {attribute} field must be {}{unit}.", parameter)),
            "in" => (!parameters.contains(&text.as_str())).then(|| format!("The selected {attribute} is invalid.")),
            "not_in" => parameters
                .contains(&text.as_str())
                .then(|| format!("The selected {attribute} is invalid.")),
            "regex" | "not_regex" => match php_regex(parameter) {
                Some(pattern) => (pattern.is_match(&text) != (name == "regex"))
                    .then(|| format!("The {attribute} field format is invalid.")),
                None => {
                    tracing::warn!(rule = %rule, "a cargo variable rule's pattern isn't supported; it isn't enforced");
                    None
                }
            },
            other => {
                tracing::debug!(rule = other, "a cargo variable rule isn't supported; it isn't enforced");
                None
            }
        };
        messages.extend(failed);
    }

    messages
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn messages(rules: &str, value: Value) -> Vec<String> {
        check(&parse_rules(rules), &value, "Jar")
    }

    #[test]
    fn parses_rule_strings_keeping_regular_expressions_whole() {
        assert_eq!(
            parse_rules(r"required|regex:/^(a|b)\.jar$/i|max:20"),
            [r"required", r"regex:/^(a|b)\.jar$/i", "max:20"]
        );
        assert_eq!(parse_rules(" nullable | string "), ["nullable", "string"]);
        assert!(parse_rules("").is_empty());
    }

    #[test]
    fn checks_values_with_laravels_messages() {
        let jar = r"required|regex:/^([\w\d._-]+)(\.jar)$/";
        assert!(messages(jar, json!("server.jar")).is_empty());
        assert_eq!(messages(jar, json!("not a jar")), ["The Jar field format is invalid."]);
        assert_eq!(messages(jar, Value::Null), ["The Jar field is required."]);
        assert!(messages("nullable|string", Value::Null).is_empty());
        assert_eq!(
            messages("string|max:3", json!("abcd")),
            ["The Jar field must not be greater than 3 characters."]
        );
        assert_eq!(
            messages("integer|max:3", json!("4")),
            ["The Jar field must not be greater than 3."]
        );
        assert_eq!(messages("integer", json!("4.5")), ["The Jar field must be an integer."]);
        assert_eq!(
            messages("numeric|between:1,5", json!("9")),
            ["The Jar field must be between 1 and 5."]
        );
        assert_eq!(messages("in:a,b", json!("c")), ["The selected Jar is invalid."]);
        assert_eq!(
            messages("boolean", json!("yes")),
            ["The Jar field must be true or false."]
        );
        assert_eq!(messages("string", json!(5)), ["The Jar field must be a string."]);
        assert!(messages("alpha_dash|min:2", json!("a-b_c")).is_empty());
        assert!(messages("unknown_rule|regex:/(?<=a)b/", json!("x")).is_empty());
        assert_eq!(
            messages(r"not_regex:/^x$/i", json!("X")),
            ["The Jar field format is invalid."]
        );
    }

    #[test]
    fn checks_the_remaining_rules() {
        assert_eq!(messages("numeric", json!("ten")), ["The Jar field must be a number."]);
        assert!(messages("numeric", json!(" 10.5 ")).is_empty());
        assert_eq!(
            messages("alpha", json!("ab1")),
            ["The Jar field must only contain letters."]
        );
        assert!(messages("alpha", json!("abc")).is_empty());
        assert_eq!(
            messages("alpha_num", json!("a-1")),
            ["The Jar field must only contain letters and numbers."]
        );
        assert!(messages("alpha_num", json!("a1")).is_empty());
        assert_eq!(
            messages("alpha_dash", json!("a b")),
            ["The Jar field must only contain letters, numbers, dashes, and underscores."]
        );
        assert_eq!(
            messages("string|min:3", json!("ab")),
            ["The Jar field must be at least 3 characters."]
        );
        assert!(messages("string|min:3", json!("abc")).is_empty());
        assert_eq!(
            messages("integer|min:3", json!("2")),
            ["The Jar field must be at least 3."]
        );
        assert!(messages("integer|max:3", json!(3)).is_empty());
        assert_eq!(
            messages("string|size:2", json!("abc")),
            ["The Jar field must be 2 characters."]
        );
        assert!(messages("string|size:2", json!("ab")).is_empty());
        assert_eq!(messages("numeric|size:2", json!("2.5")), ["The Jar field must be 2."]);
        assert!(messages("numeric|between:1,5", json!("1")).is_empty());
        assert!(messages("numeric|between:1,5", json!("5")).is_empty());
        assert_eq!(
            messages("string|between:2, 3", json!("a")),
            ["The Jar field must be between 2 and 3 characters."]
        );
        assert_eq!(messages("not_in:a,b", json!("a")), ["The selected Jar is invalid."]);
        assert!(messages("not_in:a,b", json!("c")).is_empty());
        assert!(messages("in:a,b", json!("b")).is_empty());
        assert!(messages("boolean", json!(true)).is_empty());
        assert!(messages("boolean", json!("0")).is_empty());
        // A rule with an unreadable limit is skipped, like any rule it can't apply.
        assert!(messages("max:lots|min:|between:1", json!("abcdef")).is_empty());
        // Blank values only fail `required`.
        assert!(messages("integer|min:3", json!("  ")).is_empty());
        assert_eq!(messages("required|integer", json!(" ")), ["The Jar field is required."]);
    }

    #[test]
    fn regular_expressions_take_any_php_delimiter_and_flags() {
        // Like PHP's parser, a pattern must end with its opening delimiter: a bracket pair such as
        // `(^a+$)` never closes, so it swallows the rest of the rules and is dropped.
        for rule in ["regex:(^a+$)", "regex:{^a+$}", "regex:[^a+$]", "regex:<^a+$>i"] {
            assert_eq!(parse_rules(&format!("required|{rule}|max:5")), ["required"], "{rule}");
        }
        assert!(messages("regex:%^a+$%", json!("aaa")).is_empty());
        assert!(messages("regex:#^a+$#", json!("aaa")).is_empty());
        assert_eq!(
            messages("regex:#^a+$#", json!("AAA")),
            ["The Jar field format is invalid."]
        );
        assert!(messages("regex:#^a+$#iu", json!("AAA")).is_empty());
        assert!(messages("regex:/^a.b$/s", json!("a\nb")).is_empty());
        assert_eq!(
            messages("regex:/^a.b$/", json!("a\nb")),
            ["The Jar field format is invalid."]
        );
        // A pattern Rust's regex engine can't compile isn't enforced.
        assert!(messages("regex:/(?<=a)b/", json!("b")).is_empty());
    }

    #[test]
    fn unclosed_patterns_swallow_the_rest_of_the_rule_string() {
        assert_eq!(parse_rules("regex:/a|b/|max:2"), ["regex:/a|b/", "max:2"]);
        assert_eq!(parse_rules("not_regex:/a|b/i|string"), ["not_regex:/a|b/i", "string"]);
        assert_eq!(parse_rules("required|regex:"), ["required"]);
        assert!(parse_rules("regex:x|string").is_empty());
    }
}
