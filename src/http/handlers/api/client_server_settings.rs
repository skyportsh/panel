//! The Client API's server settings (the PHP panel's `Api\V1\Client\ServerSettingController`): the
//! settings overview, renaming and choosing the Docker image. Changes are pushed to skyportd
//! (`meta.daemon_synced`).

use laravel::model::update;
use laravel::prelude::*;
use laravel::validation::{Rule, Rules, ValidatesRequest};
use serde_json::json;

use super::resource;
use super::server_access::{authorize_form_permission, authorize_server_access};
use crate::daemon;
use crate::http::handlers::client::settings::sftp_host;
use crate::models::{Allocation, Cargo, Node, Server};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::app_settings;
use crate::support::cargo_runtime_image;

/// `GET /api/v1/client/servers/{server}/settings`.
pub async fn show(auth: ApiAuth, server: Server) -> laravel::Result<Response> {
    authorize_server_access(&auth, &server, "settings.read").await?;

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

    Ok(resource(
        "server_settings",
        json!({
            "id": server.id,
            "name": server.name,
            "status": server.status,
            "docker_image": server.docker_image,
            "effective_docker_image": cargo_runtime_image::resolve(images, selected),
            "effective_docker_image_label": cargo_runtime_image::label_for(images, selected),
            "startup_command": server.startup_command_override.clone().or_else(|| cargo.startup_command.clone()),
            "startup_command_override": server.startup_command_override,
            "docker_image_override": server.docker_image_override,
            "cargo": { "id": cargo.id, "name": cargo.name, "docker_images": docker_images },
            "sftp": {
                "host": sftp_host(&node, allocation.as_ref(), settings.uses_allocation_ip_for_sftp()),
                "port": node.sftp_port,
            },
        }),
        StatusCode::OK,
        None,
    ))
}

/// `UpdateServerGeneralRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct UpdateGeneral {
    #[validate(required.message("Please enter a server name."), max_length(255))]
    name: String,
}

/// `PATCH /api/v1/client/servers/{server}/settings/general`: renames the server.
pub async fn update_general(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form_permission(&auth, &server, "settings.rename").await?;
    let input: UpdateGeneral = request.validate().await?;
    authorize_server_access(&auth, &server, "settings.rename").await?;

    let mut updated = server.clone();
    update!(updated { name: input.name }).await?;
    let fresh = Server::find_or_fail(server.id).await?;
    let synced = daemon::server::push(&server, Some(&fresh)).await?;

    Ok(resource(
        "server_settings",
        json!({ "id": fresh.id, "name": fresh.name }),
        StatusCode::OK,
        Some(json!({ "daemon_synced": synced })),
    ))
}

/// `UpdateServerStartupRequest`: one of the images of the server's cargo. Authorized by the
/// handler before it's validated.
#[laravel::input]
pub struct UpdateStartup {
    #[validate(required.message("Please choose a Docker image."))]
    docker_image: String,
}

impl ValidatesRequest for UpdateStartup {
    async fn authorize(_request: &Request) -> laravel::Result<bool> {
        Ok(true)
    }

    /// PHP's `Rule::in` over the server's cargo images.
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

/// `PATCH /api/v1/client/servers/{server}/settings/startup`: picks the Docker image.
pub async fn update_startup(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form_permission(&auth, &server, "settings.startup").await?;
    let input: UpdateStartup = request.validate().await?;
    authorize_server_access(&auth, &server, "settings.startup").await?;

    let mut updated = server.clone();
    update!(updated {
        docker_image: Some(input.docker_image)
    })
    .await?;
    let fresh = Server::find_or_fail(server.id).await?;
    let synced = daemon::server::push(&server, Some(&fresh)).await?;
    let cargo = Cargo::find_or_fail(fresh.cargo_id).await?;

    Ok(resource(
        "server_settings",
        json!({
            "id": fresh.id,
            "docker_image": fresh.docker_image,
            "effective_docker_image": cargo_runtime_image::resolve(cargo.docker_images.as_ref(), fresh.docker_image.as_deref()),
        }),
        StatusCode::OK,
        Some(json!({ "daemon_synced": synced })),
    ))
}
