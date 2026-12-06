//! The server settings page: renaming the server and choosing its Docker image
//! (`ServerSettingsController`).

use laravel::auth::Authenticated;
use laravel::inertia::{self, props};
use laravel::model::update;
use laravel::prelude::*;
use laravel::validation::{Rule, Rules};
use serde_json::json;

use crate::authorize_server_request;
use crate::daemon;
use crate::models::{Allocation, Cargo, Node, Server, User};
use crate::services::server_configuration::node_online;
use crate::services::{app_settings, server_access, server_variables};
use crate::support::cargo_runtime_image;

/// The host users connect to over SFTP (PHP's `Server::sftpHost`): the node's FQDN, or with
/// `prefer_allocation_ip` the primary allocation's alias or bind address when it has a usable one.
pub fn sftp_host(node: &Node, allocation: Option<&Allocation>, prefer_allocation_ip: bool) -> String {
    let Some(allocation) = allocation.filter(|_| prefer_allocation_ip) else {
        return node.fqdn.clone();
    };
    let alias = allocation.ip_alias.as_deref().unwrap_or_default().trim();
    if !alias.is_empty() && alias != node.fqdn {
        return alias.to_owned();
    }
    let bind_ip = allocation.bind_ip.trim();
    if !bind_ip.is_empty() && bind_ip != "0.0.0.0" && bind_ip != "::" {
        return bind_ip.to_owned();
    }

    if alias.is_empty() {
        node.fqdn.clone()
    } else {
        alias.to_owned()
    }
}

pub async fn show(user: Authenticated<User>, server: Server) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("settings.read")).await?;

    let cargo = Cargo::find_or_fail(server.cargo_id).await?;
    let node = Node::find_or_fail(server.node_id).await?;
    let allocation = match server.allocation_id {
        Some(id) => Allocation::find(id).await?,
        None => None,
    };
    let settings = app_settings::current().await?;
    let images = cargo.docker_images.as_ref();
    let selected = server.docker_image.as_deref();
    let docker_images: Vec<_> = cargo_runtime_image::images(images)
        .into_iter()
        .map(|(label, image)| json!({ "image": image, "label": label }))
        .collect();

    Ok(inertia::render(
        "server/settings",
        props! {
            server => json!({
                "cargo": { "docker_images": docker_images, "id": cargo.id, "name": cargo.name },
                "docker_image": server.docker_image,
                "startup_command": server.startup_command_override.clone().or_else(|| cargo.startup_command.clone()),
                "startup_command_override": server.startup_command_override,
                "variables": server_variables::for_users(&cargo, server.variables.as_ref()),
                "docker_image_override": server.docker_image_override,
                "effective_docker_image": cargo_runtime_image::resolve(images, selected),
                "effective_docker_image_label": cargo_runtime_image::label_for(images, selected),
                "id": server.id,
                "name": server.name,
                "node": { "id": node.id, "name": node.name, "online": node_online(&node) },
                "status": server.status,
                "sftp": {
                    "host": sftp_host(&node, allocation.as_ref(), settings.uses_allocation_ip_for_sftp()),
                    "port": node.sftp_port,
                },
            }),
        },
    )
    .into_response())
}

/// Pushes the updated server to skyportd and redirects back (PHP's `syncServerUpdate`).
async fn sync_update(server: &Server, success: &str, warning: &str) -> laravel::Result<Response> {
    let fresh = Server::find_or_fail(server.id).await?;

    Ok(if daemon::server::push(server, Some(&fresh)).await? {
        Redirect::back().with("success", success).into_response()
    } else {
        Redirect::back()
            .with("success", "Settings updated.")
            .with("warning", warning)
            .into_response()
    })
}

#[laravel::input]
pub struct UpdateGeneral {
    #[validate(required.message("Please enter a server name."), max_length(255))]
    name: String,
}
authorize_server_request!(UpdateGeneral, permission = "settings.rename");

pub async fn update_general(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<UpdateGeneral>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("settings.rename")).await?;

    let mut updated = server.clone();
    update!(updated { name: input.name }).await?;

    sync_update(
        &server,
        "Server settings updated. skyportd saved the new server state.",
        super::SYNC_WARNING,
    )
    .await
}

#[laravel::input]
pub struct UpdateStartup {
    #[validate(required.message("Please choose a Docker image."))]
    docker_image: String,
    /// Values for the cargo's variables, by `env_variable`. Only variables the cargo lets users
    /// edit are accepted; leaving one out keeps its value.
    variables: Option<serde_json::Value>,
}

impl laravel::validation::ValidatesRequest for UpdateStartup {
    async fn authorize(request: &Request) -> laravel::Result<bool> {
        server_access::request_has_permission(request, "settings.startup").await
    }

    /// PHP's `Rule::in` over the server's cargo images, checked with the other rules.
    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let server_id = request.route("server").and_then(|id| id.parse::<i64>().ok());
        let images = match server_id {
            Some(id) => match Server::find(id).await? {
                Some(server) => {
                    cargo_runtime_image::images(Cargo::find_or_fail(server.cargo_id).await?.docker_images.as_ref())
                }
                None => Vec::new(),
            },
            None => Vec::new(),
        };

        Ok(rules.field(
            "docker_image",
            [Rule::one_of(images.into_iter().map(|(_, image)| image))
                .message("Please choose a valid Docker image for this cargo.")],
        ))
    }
}

pub async fn update_startup(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<UpdateStartup>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("settings.startup")).await?;

    let cargo = Cargo::find_or_fail(server.cargo_id).await?;
    let submitted = match input.variables {
        None | Some(serde_json::Value::Null) => serde_json::Map::new(),
        Some(serde_json::Value::Object(values)) => values,
        Some(_) => {
            let mut errors = laravel::validation::InvalidInput::new();
            errors.add("variables", "The variables field must be an array.");
            return Err(errors.into());
        }
    };
    let mut errors = laravel::validation::InvalidInput::new();
    for key in submitted.keys() {
        if !server_variables::user_may_edit(&cargo, key) {
            errors.add(format!("variables.{key}"), "This variable can't be changed.");
        }
    }
    if errors.is_empty() {
        server_variables::validate(&cargo, Some(&serde_json::Value::Object(submitted.clone())), &mut errors);
    }
    if !errors.is_empty() {
        return Err(errors.into());
    }

    let mut merged = match &server.variables {
        Some(serde_json::Value::Object(values)) => values.clone(),
        _ => serde_json::Map::new(),
    };
    merged.extend(submitted);
    let variables = server_variables::overrides(&cargo, &merged);

    let mut updated = server.clone();
    update!(updated {
        docker_image: Some(input.docker_image),
        variables: Some(serde_json::Value::Object(variables)),
    })
    .await?;

    let success = if matches!(updated.status.as_str(), "offline" | "install_failed" | "pending") {
        "Startup settings updated. They apply the next time the server starts."
    } else {
        "Startup settings updated. Restart the server to apply them."
    };

    sync_update(
        &server,
        success,
        "skyportd could not be updated automatically. The new Docker image will be applied once this server can be synced again.",
    )
    .await
}
