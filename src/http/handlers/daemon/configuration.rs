//! `POST /api/daemon/enroll` (the PHP panel's `Daemon\ConfigurationController`).

use laravel::prelude::*;
use laravel::validation::{Field, InputValue, RuleError, ValidationRule};
use serde_json::Value;

use super::message;
use crate::services::node_configuration::{self, Enrollment};

/// skyportd's enrollment request (`ConfigureDaemonRequest`).
#[laravel::input]
#[validate(anyone)]
pub struct EnrollDaemon {
    #[validate(required)]
    pub token: String,
    #[validate(required, uuid)]
    pub uuid: String,
    #[validate(required, max_length(50))]
    pub version: String,
    #[validate(required, min_value(1))]
    pub protocol_version: i64,
    #[validate(max_length(255))]
    pub hostname: Option<String>,
    #[validate(ip)]
    pub reported_ip: Option<String>,
    #[validate(max_length(100))]
    pub os: Option<String>,
    #[validate(max_length(100))]
    pub arch: Option<String>,
    #[validate(IsArray)]
    pub capabilities: Option<Value>,
    #[validate(IsArray)]
    pub docker: Option<Value>,
}

/// Laravel's `array` rule: a JSON object or list.
pub struct IsArray;

impl ValidationRule for IsArray {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match field.value {
            None | Some(InputValue::Null | InputValue::Array(_) | InputValue::Object(_)) => Ok(()),
            Some(_) => Err(field.reject("The :attribute field must be an array.")),
        }
    }
}

pub async fn store(Valid(input): Valid<EnrollDaemon>) -> laravel::Result<Response> {
    let enrollment = Enrollment {
        token: &input.token,
        uuid: &input.uuid,
        version: &input.version,
        protocol_version: input.protocol_version,
    };

    Ok(match node_configuration::enroll(&enrollment).await? {
        Ok(payload) => (StatusCode::CREATED, Json(payload)).into_response(),
        Err(error) => message(StatusCode::UNPROCESSABLE_ENTITY, &error),
    })
}
