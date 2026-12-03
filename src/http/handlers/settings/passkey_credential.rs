//! Reading the `credential` a browser's WebAuthn call returns, with the PHP form requests'
//! messages for missing or oversized fields.

use laravel::validation::InvalidInput;
use serde_json::Value;

fn path_name(path: &[&str]) -> String {
    format!("credential.{}", path.join("."))
}

fn lookup<'a>(credential: &'a Value, path: &[&str]) -> &'a Value {
    path.iter().fold(credential, |value, key| &value[*key])
}

/// The string at `path`, or an error when it's missing, not a string or longer than `max`.
pub fn required_string(credential: &Value, path: &[&str], max: usize, errors: &mut InvalidInput) -> Option<String> {
    let field = path_name(path);
    match lookup(credential, path) {
        Value::String(text) if !text.is_empty() => {
            if text.chars().count() > max {
                errors.add(
                    &field,
                    format!("The {field} field must not be greater than {max} characters."),
                );
                return None;
            }
            Some(text.clone())
        }
        Value::Null | Value::String(_) => {
            errors.add(&field, format!("The {field} field is required."));
            None
        }
        _ => {
            errors.add(&field, format!("The {field} field must be a string."));
            None
        }
    }
}

/// The string at `path`, when there is one.
pub fn optional_string(credential: &Value, path: &[&str]) -> Option<String> {
    lookup(credential, path).as_str().map(str::to_owned)
}

/// `credential.response.transports`: a list of strings, or none.
pub fn transports(credential: &Value, errors: &mut InvalidInput) -> Option<Vec<String>> {
    match &credential["response"]["transports"] {
        Value::Null => None,
        Value::Array(items) => {
            let mut transports = Vec::new();
            for (index, item) in items.iter().enumerate() {
                match item.as_str() {
                    Some(transport) => transports.push(transport.to_owned()),
                    None => {
                        errors.add(
                            format!("credential.response.transports.{index}"),
                            format!("The credential.response.transports.{index} field must be a string."),
                        );
                    }
                }
            }
            Some(transports)
        }
        _ => {
            errors.add(
                "credential.response.transports",
                "The credential.response.transports field must be an array.",
            );
            None
        }
    }
}
