//! `services::server_variables` against stored cargos: which variables count, how submitted values
//! are checked, and which values are kept as overrides (PHP's `App\Support\ServerVariables`).

use app::models::Cargo;
use app::services::server_variables;
use laravel::testing::prelude::*;
use laravel::validation::InvalidInput;
use serde_json::{Map, Value, json};

async fn cargo(variables: Value) -> laravel::Result<Cargo> {
    Cargo::factory()
        .state(move |cargo, _| cargo.variables(Some(variables.clone())))
        .create()
        .await
}

fn errors_for(cargo: &Cargo, submitted: Option<&Value>) -> Vec<(String, Vec<String>)> {
    let mut errors = InvalidInput::new();
    server_variables::validate(cargo, submitted, &mut errors);
    errors
        .errors()
        .iter()
        .map(|(field, messages)| (field.clone(), messages.clone()))
        .collect()
}

#[laravel::test]
async fn only_variables_with_valid_names_count_and_the_last_one_wins(_app: Application) -> laravel::Result<()> {
    let cargo = cargo(json!([
        { "env_variable": "1BAD", "rules": "required" },
        { "env_variable": "HAS SPACE", "rules": "required" },
        { "name": "First", "env_variable": "PORT", "rules": "required|integer" },
        { "rules": "required" },
        { "name": "", "env_variable": "PORT", "rules": "required|integer|max:10", "default_value": 5 },
        { "env_variable": "_under_score", "default_value": true },
    ]))
    .await?;

    let keys: Vec<String> = server_variables::definitions(&cargo)
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    assert_eq!(keys, ["PORT", "_under_score"]);

    // The later `PORT` replaced the first, and without a name its key labels the messages.
    assert_eq!(
        errors_for(&cargo, Some(&json!({ "PORT": "11", "1BAD": "", "HAS SPACE": "" }))),
        [(
            "variables.PORT".to_owned(),
            vec!["The PORT field must not be greater than 10.".to_owned()]
        )]
    );

    let none = cargo_without_variables().await?;
    assert!(server_variables::definitions(&none).is_empty());

    Ok(())
}

async fn cargo_without_variables() -> laravel::Result<Cargo> {
    Cargo::factory()
        .state(|cargo, _| cargo.variables(None::<Value>))
        .create()
        .await
}

#[laravel::test]
async fn submitted_variables_are_checked_only_when_present(_app: Application) -> laravel::Result<()> {
    let cargo = cargo(json!([
        { "name": "Server Jar", "env_variable": "JAR", "rules": "required|string" },
        { "name": "Version", "env_variable": "VERSION", "rules": "nullable|string|max:3" },
    ]))
    .await?;

    assert!(errors_for(&cargo, None).is_empty());
    assert!(errors_for(&cargo, Some(&Value::Null)).is_empty());
    assert!(errors_for(&cargo, Some(&json!({}))).is_empty());
    assert!(errors_for(&cargo, Some(&json!({ "VERSION": null }))).is_empty());
    assert_eq!(
        errors_for(&cargo, Some(&json!({ "JAR": "", "VERSION": "1.21" }))),
        [
            (
                "variables.JAR".to_owned(),
                vec!["The Server Jar field is required.".to_owned()]
            ),
            (
                "variables.VERSION".to_owned(),
                vec!["The Version field must not be greater than 3 characters.".to_owned()]
            ),
        ]
    );
    // A list is an array to PHP, keyed by position, so no variable is named in it.
    assert!(errors_for(&cargo, Some(&json!(["", "1.21.4"]))).is_empty());
    for not_an_array in [json!("JAR=x"), json!(5), json!(true)] {
        assert_eq!(
            errors_for(&cargo, Some(&not_an_array)),
            [(
                "variables".to_owned(),
                vec!["The variables field must be an array.".to_owned()]
            )]
        );
    }

    Ok(())
}

#[laravel::test]
async fn only_values_that_differ_from_the_defaults_are_kept(_app: Application) -> laravel::Result<()> {
    let cargo = cargo(json!([
        { "env_variable": "JAR", "default_value": "server.jar" },
        { "env_variable": "PORT", "default_value": 25565 },
        { "env_variable": "EULA", "default_value": true },
        { "env_variable": "MOTD" },
        { "env_variable": "UNSET", "default_value": "x" },
    ]))
    .await?;
    let submitted: Map<String, Value> = serde_json::from_value(json!({
        "JAR": "server.jar",
        "PORT": "25566",
        "EULA": "1",
        "MOTD": null,
        "UNKNOWN": "dropped",
    }))
    .expect("an object");

    assert_eq!(
        Value::Object(server_variables::overrides(&cargo, &submitted)),
        json!({ "PORT": "25566" })
    );

    let changed: Map<String, Value> = serde_json::from_value(json!({
        "JAR": "paper.jar",
        "PORT": 25565,
        "EULA": false,
        "MOTD": "Hello",
    }))
    .expect("an object");
    assert_eq!(
        Value::Object(server_variables::overrides(&cargo, &changed)),
        json!({ "JAR": "paper.jar", "EULA": "", "MOTD": "Hello" })
    );

    Ok(())
}
