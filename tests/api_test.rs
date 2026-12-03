//! Ports of `tests/Feature/Api/V1` for what the Rust panel serves so far: the security headers and
//! error format of `/api/v1`, API key authentication (`ApiKeyAuthenticationTest`), the docs and
//! OpenAPI document (`OpenApiDocumentationTest`), and the Client account and permission endpoints.

use app::models::{ApiKey, User};
use app::services::api_keys::{self, ApiKeyChanges, NewApiKey, verified_cache_key};
use app::services::panel_version;
use app::support::hashing::sha256_hex;
use laravel::cache;
use laravel::model::update;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::json;

fn app_with(envs: &'static [(&'static str, &'static str)]) -> Application {
    app::testing::configure().with_envs(envs.iter().copied()).create()
}

fn redacted_app() -> Application {
    app_with(&[("API_EXPOSE_VERSION", "false")])
}

fn docs_disabled_app() -> Application {
    app_with(&[("API_PUBLIC_DOCS_ENABLED", "false")])
}

fn tight_docs_app() -> Application {
    app_with(&[("SKYPORT_API_DOCS_RATE_LIMIT", "2")])
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

/// Issues a key for `user` through the service and returns it with its plain-text token.
async fn issue(user: &User, kind: &str, attributes: NewApiKey) -> laravel::Result<(ApiKey, String)> {
    Ok(api_keys::create(user, kind, attributes)
        .await?
        .expect("the key is valid"))
}

async fn client_key(user: &User, permissions: &[&str]) -> laravel::Result<(ApiKey, String)> {
    issue(
        user,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "Key".to_owned(),
            permissions: strings(permissions),
            ..NewApiKey::default()
        },
    )
    .await
}

// ---------------------------------------------------------------- health, headers and docs

#[laravel::test]
async fn health_returns_readiness_metadata_and_security_headers(app: Application) {
    app.get("/api/v1/health")
        .header("X-Request-Id", "trace-health-123")
        .await
        .assert_ok()
        .assert_header("x-request-id", "trace-health-123")
        .assert_header("x-content-type-options", "nosniff")
        .assert_header("x-frame-options", "DENY")
        .assert_header("referrer-policy", "no-referrer")
        .assert_header("cache-control", "no-store, private")
        .assert_json_path("object", "health")
        .assert_json_path("attributes.status", "ok")
        .assert_json_path("attributes.api_version", "v1")
        .assert_json_path("attributes.panel_version", panel_version::current())
        .assert_json_path("attributes.protocol_version", 3);

    let response = app.get("/api/v1/health").header("X-Request-Id", "bad id!").await;
    let id = response.header("x-request-id").unwrap().to_owned();
    assert_ne!(id, "bad id!");
    assert_eq!(id.len(), 36, "{id}");
}

#[laravel::test]
async fn api_responses_over_https_carry_hsts(app: Application) {
    app.get("https://localhost/api/v1/health")
        .await
        .assert_ok()
        .assert_header("strict-transport-security", "max-age=31536000; includeSubDomains");
    app.get("/api/v1/health")
        .await
        .assert_header_missing("strict-transport-security");
    // Error responses are hardened too, and never cached.
    app.get("https://localhost/api/v1/client/account")
        .await
        .assert_unauthorized()
        .assert_header("strict-transport-security", "max-age=31536000; includeSubDomains")
        .assert_header("cache-control", "no-store, private")
        .assert_header("www-authenticate", "Bearer realm=\"Skyport API\"");
}

fn behind_a_proxy() -> Application {
    app_with(&[("TRUSTED_PROXIES", " 198.51.100.1 , ,")])
}

fn with_app_version() -> Application {
    app_with(&[("APP_VERSION", "9.9.9-test")])
}

/// Without `TRUSTED_PROXIES`, nobody can claim HTTPS (or another client address) with forwarded
/// headers.
#[laravel::test]
async fn forwarded_headers_are_ignored_without_trusted_proxies(app: Application) {
    app.get("/api/v1/health")
        .with_ip([198, 51, 100, 1])
        .header("X-Forwarded-Proto", "https")
        .await
        .assert_ok()
        .assert_header_missing("strict-transport-security");
}

#[laravel::test(app = behind_a_proxy)]
async fn forwarded_headers_count_only_from_trusted_proxies(app: Application) {
    app.get("/api/v1/health")
        .with_ip([198, 51, 100, 1])
        .header("X-Forwarded-Proto", "https")
        .await
        .assert_ok()
        .assert_header("strict-transport-security", "max-age=31536000; includeSubDomains");
    app.get("/api/v1/health")
        .with_ip([203, 0, 113, 9])
        .header("X-Forwarded-Proto", "https")
        .await
        .assert_ok()
        .assert_header_missing("strict-transport-security");
}

#[laravel::test(app = with_app_version)]
async fn app_version_overrides_the_reported_version(app: Application) {
    assert_eq!(panel_version::current(), "9.9.9-test");
    app.get("/api/v1/health")
        .await
        .assert_json_path("attributes.panel_version", "9.9.9-test");
}

#[laravel::test]
async fn openapi_document_validates_and_supports_etags(app: Application) {
    let response = app.get("/api/v1/openapi.json").await;
    response
        .assert_ok()
        .assert_header_present("etag")
        .assert_header("x-robots-tag", "noindex, nofollow")
        .assert_header("cache-control", "public, max-age=300")
        .assert_json_path("openapi", "3.1.0")
        .assert_json_path("info.version", panel_version::current())
        .assert_json_path("info.x-protocol-version", 3)
        .assert_json_path("servers.0.url", "http://localhost")
        .assert_json_path("components.securitySchemes.ClientApiKey.type", "http")
        .assert_json_path("components.securitySchemes.ClientApiKey.scheme", "bearer")
        .assert_json_path("components.securitySchemes.ApplicationApiKey.scheme", "bearer");
    let etag = response.header("etag").unwrap().to_owned();
    assert!(etag.starts_with('"') && etag.len() == 42, "{etag}");

    app.get("/api/v1/openapi.json")
        .header("If-None-Match", &etag)
        .await
        .assert_status(304)
        .assert_header("etag", &etag);
}

#[laravel::test(app = redacted_app)]
async fn versions_are_redacted_when_not_exposed(app: Application) {
    app.get("/api/v1/health")
        .await
        .assert_ok()
        .assert_json_missing_path("attributes.panel_version")
        .assert_json_missing_path("attributes.protocol_version");

    app.get("/api/v1/openapi.json")
        .await
        .assert_ok()
        .assert_json_path("info.version", "v1")
        .assert_json_missing_path("info.x-protocol-version");
}

#[laravel::test(app = docs_disabled_app)]
async fn docs_can_be_turned_off(app: Application) {
    app.get("/docs/api").await.assert_not_found();
    app.get("/api/v1/openapi.json")
        .await
        .assert_not_found()
        .assert_json_path("errors.0.code", "NotFoundHttpException")
        .assert_header("cache-control", "no-store, private");
    app.get("/api/v1/health").await.assert_ok();
}

#[laravel::test(app = tight_docs_app)]
async fn the_docs_are_throttled_per_ip(app: Application) {
    let ip = [198, 51, 100, 88];
    app.get("/docs/api").with_ip(ip).await.assert_ok();
    app.get("/docs/api").with_ip(ip).await.assert_ok();
    app.get("/docs/api").with_ip(ip).await.assert_too_many_requests();

    app.get("/api/v1/health").with_ip([198, 51, 100, 89]).await.assert_ok();
    app.get("/api/v1/health").with_ip([198, 51, 100, 89]).await.assert_ok();
    app.get("/api/v1/health")
        .with_ip([198, 51, 100, 89])
        .await
        .assert_too_many_requests()
        .assert_json_path("errors.0.code", "TooManyRequestsHttpException")
        .assert_header_present("retry-after");
}

#[laravel::test]
async fn the_docs_page_renders_for_guests_and_users(app: Application) -> laravel::Result<()> {
    app.get("/docs/api")
        .await
        .assert_ok()
        .assert_header("x-robots-tag", "noindex, nofollow")
        .assert_header("x-frame-options", "DENY")
        .assert_inertia()
        .component("docs/api")
        .equals("openApiUrl", "/api/v1/openapi.json")
        .equals("version", panel_version::current())
        .equals("prefixes", json!({ "client": "skp_c_", "application": "skp_a_" }))
        .equals("rateLimits.client", 120)
        .equals("paginationConfig.max_per_page", 100);

    let user = app::testing::user().await?;
    app.get("/docs/api")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("docs/api");

    Ok(())
}

// ---------------------------------------------------------------- authentication

#[laravel::test]
async fn bad_tokens_are_rejected(app: Application) -> laravel::Result<()> {
    let user = User::factory().admin().create().await?;
    let (valid, token) = client_key(&user, &["account.read"]).await?;
    let (mut revoked, revoked_token) = client_key(&user, &["account.read"]).await?;
    update!(revoked {
        revoked_at: Some(laravel::now().timestamp())
    })
    .await?;
    let (_, expired_token) = issue(
        &user,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "Expired".to_owned(),
            permissions: strings(&["account.read"]),
            expires_at: Some((laravel::now() - 1.minute()).timestamp()),
            ..NewApiKey::default()
        },
    )
    .await?;
    let wrong_secret = format!("skp_c_{}_{}", valid.identifier, "a".repeat(48));

    app.get("/api/v1/client/account")
        .await
        .assert_unauthorized()
        .assert_header("www-authenticate", "Bearer realm=\"Skyport API\"")
        .assert_json_path("errors.0.code", "AuthenticationException")
        .assert_json_path("message", "Missing Bearer API token.");
    for (bad, message) in [
        ("invalid-token-format", "Invalid API token format."),
        (wrong_secret.as_str(), "Invalid API credentials."),
        (revoked_token.as_str(), "This API key has been revoked."),
        (expired_token.as_str(), "This API key has expired."),
    ] {
        app.get("/api/v1/client/account")
            .token(bad)
            .await
            .assert_unauthorized()
            .assert_json_path("errors.0.status", "401")
            .assert_json_path("errors.0.detail", message);
    }

    app.get("/api/v1/client/account")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("object", "account")
        .assert_json_path("attributes.email", &user.email)
        .assert_json_path("attributes.is_admin", true)
        .assert_json_path("attributes.api_key.id", valid.id)
        .assert_json_path("attributes.api_key.permissions", json!(["account.read"]))
        .assert_json_path("attributes.api_key.user.id", user.id)
        .assert_json_missing_path("attributes.api_key.token_hash");

    Ok(())
}

#[laravel::test]
async fn client_and_application_tokens_stay_separate(app: Application) -> laravel::Result<()> {
    let admin = User::factory().admin().create().await?;
    let (client, client_token) = client_key(&admin, &["*"]).await?;
    let (_, application_token) = issue(
        &admin,
        ApiKey::TYPE_APPLICATION,
        NewApiKey {
            name: "App".to_owned(),
            permissions: strings(&["*"]),
            ..NewApiKey::default()
        },
    )
    .await?;

    app.get("/api/v1/client/account")
        .token(&application_token)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "AuthorizationException")
        .assert_json_path("message", "This endpoint requires a client API key.");

    // Swapping the prefix doesn't turn an application key into a client one.
    let forged = application_token.replacen("skp_a_", "skp_c_", 1);
    app.get("/api/v1/client/account")
        .token(&forged)
        .await
        .assert_unauthorized();
    app.get("/api/v1/client/account").token(&client_token).await.assert_ok();
    assert_eq!(client.r#type, ApiKey::TYPE_CLIENT);

    // Only admins hold application keys.
    let user = app::testing::user().await?;
    let refused = api_keys::create(
        &user,
        ApiKey::TYPE_APPLICATION,
        NewApiKey {
            name: "Nope".to_owned(),
            permissions: strings(&["*"]),
            ..NewApiKey::default()
        },
    )
    .await?;
    assert_eq!(
        refused.unwrap_err(),
        "Application API keys may only be issued for administrator accounts."
    );

    Ok(())
}

#[laravel::test]
async fn the_verified_key_is_cached_and_flushed_on_changes(app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let (parent, parent_token) = client_key(&user, &["account.*"]).await?;
    let (child, child_token) = issue(
        &user,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "Child".to_owned(),
            permissions: strings(&["account.read"]),
            parent_id: Some(parent.id),
            ..NewApiKey::default()
        },
    )
    .await?;

    app.get("/api/v1/client/account").token(&parent_token).await.assert_ok();
    app.get("/api/v1/client/account").token(&child_token).await.assert_ok();
    let child_cache = verified_cache_key(ApiKey::TYPE_CLIENT, &child.identifier, &child.token_hash);
    let cached: Option<serde_json::Value> = cache::get(&child_cache).await?;
    let cached = cached.expect("the verified key is cached");
    assert!(cached.get("token_hash").is_none());
    assert_eq!(cached["permissions"], json!(["account.read"]));

    // Revoking the parent revokes and forgets the child at once.
    api_keys::update(
        &parent,
        ApiKeyChanges {
            revoked: Some(true),
            ..ApiKeyChanges::default()
        },
    )
    .await?
    .unwrap();
    assert!(cache::get::<serde_json::Value>(&child_cache).await?.is_none());
    app.get("/api/v1/client/account")
        .token(&child_token)
        .await
        .assert_unauthorized()
        .assert_json_path("message", "This API key has been revoked.");
    assert!(ApiKey::find_or_fail(child.id).await?.revoked_at.is_some());

    Ok(())
}

#[laravel::test]
async fn suspended_owners_are_refused_at_once(app: Application) -> laravel::Result<()> {
    let mut user = app::testing::user().await?;
    let (_, token) = client_key(&user, &["*"]).await?;
    app.get("/api/v1/client/account").token(&token).await.assert_ok();

    update!(user {
        suspended_at: Some(laravel::now().timestamp())
    })
    .await?;
    app.get("/api/v1/client/account")
        .token(&token)
        .await
        .assert_forbidden()
        .assert_json_path("message", "The account associated with this API key is suspended.");

    Ok(())
}

#[laravel::test]
async fn child_keys_are_narrowed_by_their_ancestors(app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let (parent, _) = issue(
        &user,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "Parent".to_owned(),
            permissions: strings(&["account.read", "server.read"]),
            allowed_servers: Some(vec![1, 2]),
            rate_limit: Some(7),
            ..NewApiKey::default()
        },
    )
    .await?;
    let (_, token) = issue(
        &user,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "Child".to_owned(),
            permissions: strings(&["account.*", "file.read"]),
            parent_id: Some(parent.id),
            allowed_servers: Some(vec![2, 3]),
            ..NewApiKey::default()
        },
    )
    .await?;

    app.get("/api/v1/client/account")
        .token(&token)
        .await
        .assert_ok()
        .assert_header("x-ratelimit-limit", "7")
        .assert_json_path("attributes.api_key.permissions", json!(["account.read"]))
        .assert_json_path("attributes.api_key.allowed_servers", json!([2]))
        .assert_json_path("attributes.api_key.rate_limit", 7);

    // An expired ancestor expires the chain.
    let mut parent = parent;
    update!(parent {
        expires_at: Some((laravel::now() - 1.minute()).timestamp())
    })
    .await?;
    api_keys::flush_cache_tree(&parent).await?;
    app.get("/api/v1/client/account")
        .token(&token)
        .await
        .assert_unauthorized()
        .assert_json_path("message", "This API key has expired.");

    Ok(())
}

#[laravel::test]
async fn unscoped_children_inherit_the_ancestors_scope_and_expiry(_app: Application) -> laravel::Result<()> {
    use app::services::api_key_authentication::authenticate;

    let user = app::testing::user().await?;
    let soon = (laravel::now() + 1.days()).timestamp();
    let (root, _) = issue(
        &user,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "Root".to_owned(),
            permissions: strings(&["*"]),
            allowed_servers: Some(vec![4, 5]),
            expires_at: Some(soon),
            ..NewApiKey::default()
        },
    )
    .await?;
    let (parent, _) = issue(
        &user,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "Parent".to_owned(),
            permissions: strings(&["*"]),
            parent_id: Some(root.id),
            expires_at: Some((laravel::now() + 10.days()).timestamp()),
            ..NewApiKey::default()
        },
    )
    .await?;
    let (_, token) = issue(
        &user,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "Child".to_owned(),
            permissions: strings(&["server.read"]),
            parent_id: Some(parent.id),
            ..NewApiKey::default()
        },
    )
    .await?;

    let auth = authenticate(Some(&token), None, ApiKey::TYPE_CLIENT)
        .await?
        .expect("the child key authenticates");
    // Wildcard ancestors don't narrow the permissions, a scoped one narrows an unscoped child, and
    // the earliest expiry along the chain wins.
    assert!(auth.key.has_permission("server.read"));
    assert!(!auth.key.has_permission("server.delete"));
    assert_eq!(auth.key.allowed_servers, Some(vec![4, 5]));
    assert!(auth.key.allows_server(4));
    assert!(!auth.key.allows_server(6));
    assert_eq!(
        auth.key.expires_at.map(|expires_at| expires_at.as_second()),
        Some(soon.as_second())
    );

    Ok(())
}

/// Keys written straight to the table (as the PHP panel or a factory would) authenticate by
/// identifier and secret hash, and their revocation, expiry and type are honoured.
#[laravel::test]
async fn stored_keys_authenticate_by_their_secret_hash(app: Application) -> laravel::Result<()> {
    let admin = User::factory().admin().create().await?;
    // Each key needs its own secret: `token_hash` is unique.
    let secret_of = |key: &ApiKey| {
        let letter = if key.r#type == ApiKey::TYPE_APPLICATION {
            'A'
        } else if key.revoked_at.is_some() {
            'R'
        } else if key.expires_at.is_some() {
            'E'
        } else {
            'S'
        };
        letter.to_string().repeat(ApiKey::SECRET_LENGTH)
    };
    let admin_id = admin.id;
    let key = |factory: app::models::ApiKeyFactory, letter: char| {
        factory
            .with_secret(letter.to_string().repeat(ApiKey::SECRET_LENGTH))
            .state(move |key, _| key.user_id(admin_id).permissions(json!(["*"])))
    };
    let token = |key: &ApiKey, prefix: &str| format!("{prefix}{}_{}", key.identifier, secret_of(key));

    let valid = key(ApiKey::factory(), 'S').create().await?;
    app.get("/api/v1/client/account")
        .token(token(&valid, ApiKey::PREFIX_CLIENT))
        .await
        .assert_ok();
    // The right identifier with another secret is refused.
    app.get("/api/v1/client/account")
        .token(format!("skp_c_{}_{}", valid.identifier, "T".repeat(48)))
        .await
        .assert_unauthorized()
        .assert_json_path("message", "Invalid API credentials.");

    let revoked = key(ApiKey::factory().revoked(), 'R').create().await?;
    app.get("/api/v1/client/account")
        .token(token(&revoked, ApiKey::PREFIX_CLIENT))
        .await
        .assert_unauthorized()
        .assert_json_path("message", "This API key has been revoked.");

    let expired = key(ApiKey::factory().expired(), 'E').create().await?;
    app.get("/api/v1/client/account")
        .token(token(&expired, ApiKey::PREFIX_CLIENT))
        .await
        .assert_unauthorized()
        .assert_json_path("message", "This API key has expired.");

    let application = key(ApiKey::factory().application(), 'A').create().await?;
    assert_eq!(application.r#type, ApiKey::TYPE_APPLICATION);
    app.get("/api/v1/application/users")
        .token(token(&application, ApiKey::PREFIX_APPLICATION))
        .await
        .assert_ok();
    // An application key's identifier presented as a client key is unknown there.
    app.get("/api/v1/client/account")
        .token(token(&application, ApiKey::PREFIX_CLIENT))
        .await
        .assert_unauthorized();

    Ok(())
}

#[laravel::test]
async fn broken_ancestor_chains_revoke_the_key(app: Application) -> laravel::Result<()> {
    let admin = User::factory().admin().create().await?;
    let (application, _) = issue(
        &admin,
        ApiKey::TYPE_APPLICATION,
        NewApiKey {
            name: "App".to_owned(),
            permissions: strings(&["*"]),
            ..NewApiKey::default()
        },
    )
    .await?;
    let (mut first, first_token) = client_key(&admin, &["account.read"]).await?;
    let (second, second_token) = issue(
        &admin,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "Second".to_owned(),
            permissions: strings(&["account.read"]),
            parent_id: Some(first.id),
            ..NewApiKey::default()
        },
    )
    .await?;

    // A client key under an application key is refused.
    let mut mixed = second.clone();
    update!(mixed {
        parent_id: Some(application.id)
    })
    .await?;
    app.get("/api/v1/client/account")
        .token(&second_token)
        .await
        .assert_unauthorized()
        .assert_json_path("message", "This API key has been revoked.");

    // So is a cycle.
    update!(mixed {
        parent_id: Some(first.id)
    })
    .await?;
    update!(first {
        parent_id: Some(second.id)
    })
    .await?;
    for token in [&first_token, &second_token] {
        app.get("/api/v1/client/account")
            .token(token)
            .await
            .assert_unauthorized()
            .assert_json_path("message", "This API key has been revoked.");
    }

    Ok(())
}

#[laravel::test]
async fn ancestor_chains_deeper_than_sixteen_keys_revoke_the_key(app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let mut chain = Vec::new();
    for _ in 0..18 {
        chain.push(client_key(&user, &["account.read"]).await?);
    }
    for index in 1..chain.len() {
        let parent_id = chain[index - 1].0.id;
        let key = &mut chain[index].0;
        update!(key {
            parent_id: Some(parent_id)
        })
        .await?;
    }

    // Sixteen ancestors are allowed; the seventeenth is one too many.
    app.get("/api/v1/client/account").token(&chain[16].1).await.assert_ok();
    app.get("/api/v1/client/account")
        .token(&chain[17].1)
        .await
        .assert_unauthorized()
        .assert_json_path("message", "This API key has been revoked.");

    Ok(())
}

#[laravel::test]
async fn unknown_identifiers_are_remembered_and_owners_are_read_every_time(app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let (key, token) = client_key(&user, &["account.read"]).await?;
    let unknown = format!("skp_c_{}_{}", "u".repeat(16), "Z".repeat(48));

    app.get("/api/v1/client/account")
        .token(&unknown)
        .await
        .assert_unauthorized();
    assert_eq!(
        cache::get::<bool>(&api_keys::negative_cache_key(ApiKey::TYPE_CLIENT, &"u".repeat(16))).await?,
        Some(true)
    );
    app.get("/api/v1/client/account")
        .token(&unknown)
        .await
        .assert_unauthorized()
        .assert_json_path("message", "Invalid API credentials.");

    // A cached key stops working as soon as its owner is gone.
    app.get("/api/v1/client/account").token(&token).await.assert_ok();
    assert!(
        cache::get::<serde_json::Value>(&verified_cache_key(
            ApiKey::TYPE_CLIENT,
            &key.identifier,
            &key.token_hash
        ))
        .await?
        .is_some()
    );
    let id = user.id;
    laravel::db::query!("delete from users where id = {id}")
        .update()
        .await?;
    app.get("/api/v1/client/account")
        .token(&token)
        .await
        .assert_unauthorized()
        .assert_json_path("message", "Invalid API credentials.");

    Ok(())
}

#[laravel::test]
async fn ip_allowlists_are_enforced_and_last_use_is_debounced(app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let (key, token) = issue(
        &user,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "CIDR".to_owned(),
            permissions: strings(&["account.read"]),
            allowed_ips: Some(strings(&["203.0.113.0/24"])),
            ..NewApiKey::default()
        },
    )
    .await?;

    app.get("/api/v1/client/account")
        .token(&token)
        .with_ip([198, 51, 100, 12])
        .header("X-Forwarded-For", "203.0.113.9")
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "AuthorizationException");

    app.get("/api/v1/client/account")
        .token(&token)
        .with_ip([203, 0, 113, 44])
        .await
        .assert_ok();
    let first = ApiKey::find_or_fail(key.id).await?;
    assert!(first.last_used_at.is_some());
    assert_eq!(first.last_used_ip.as_deref(), Some("203.0.113.44"));

    app.travel(10.seconds());
    app.get("/api/v1/client/account")
        .token(&token)
        .with_ip([203, 0, 113, 99])
        .await
        .assert_ok();
    let second = ApiKey::find_or_fail(key.id).await?;
    assert_eq!(second.last_used_at, first.last_used_at);
    assert_eq!(second.last_used_ip.as_deref(), Some("203.0.113.44"));

    app.travel(65.seconds());
    app.get("/api/v1/client/account")
        .token(&token)
        .with_ip([203, 0, 113, 99])
        .await
        .assert_ok();
    let third = ApiKey::find_or_fail(key.id).await?;
    assert_eq!(third.last_used_ip.as_deref(), Some("203.0.113.99"));
    assert!(third.last_used_at > first.last_used_at);

    // An empty allowlist admits nothing.
    let (_, closed) = issue(
        &user,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "Closed".to_owned(),
            permissions: strings(&["*"]),
            allowed_ips: Some(Vec::new()),
            ..NewApiKey::default()
        },
    )
    .await?;
    app.get("/api/v1/client/account")
        .token(&closed)
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn repeated_failures_are_throttled_before_lookup(app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let (key, _) = client_key(&user, &["account.read"]).await?;
    let bad = format!("skp_c_{}_{}", key.identifier, "Z".repeat(48));
    let ip = [198, 51, 100, 77];

    for _ in 0..15 {
        app.get("/api/v1/client/account")
            .token(&bad)
            .with_ip(ip)
            .await
            .assert_unauthorized();
    }

    app.get("/api/v1/client/account")
        .token(&bad)
        .with_ip(ip)
        .await
        .assert_too_many_requests()
        .assert_header_present("retry-after")
        .assert_json_path("errors.0.code", "TooManyRequestsHttpException")
        .assert_json_path(
            "message",
            "Too many failed API authentication attempts. Please retry later.",
        );

    // The identifier is throttled from every address.
    app.get("/api/v1/client/account")
        .token(&bad)
        .with_ip([198, 51, 100, 78])
        .await
        .assert_too_many_requests();

    Ok(())
}

#[laravel::test]
async fn repeated_failures_from_one_address_are_throttled_across_identifiers(app: Application) {
    let ip = [198, 51, 100, 90];

    for attempt in 0..30 {
        let bad = format!("skp_c_{:0>16}_{}", attempt, "Z".repeat(48));
        app.get("/api/v1/client/account")
            .token(&bad)
            .with_ip(ip)
            .await
            .assert_unauthorized();
    }

    // A new identifier from the same address is refused before it's looked up.
    let fresh = format!("skp_c_{}_{}", "f".repeat(16), "Z".repeat(48));
    let response = app.get("/api/v1/client/account").token(&fresh).with_ip(ip).await;
    response
        .assert_too_many_requests()
        .assert_json_path("errors.0.code", "TooManyRequestsHttpException")
        .assert_json_path(
            "message",
            "Too many failed API authentication attempts. Please retry later.",
        );
    let retry_after: u64 = response.header("retry-after").unwrap().parse().unwrap();
    assert!((1..=60).contains(&retry_after), "{retry_after}");
    // Even a request with no token at all.
    app.get("/api/v1/client/account")
        .with_ip(ip)
        .await
        .assert_too_many_requests();

    // Other addresses are unaffected.
    app.get("/api/v1/client/account")
        .token(&fresh)
        .with_ip([198, 51, 100, 91])
        .await
        .assert_unauthorized();
}

#[laravel::test]
async fn custom_rate_limits_apply_with_headers(app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let (_, token) = issue(
        &user,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "Tight".to_owned(),
            permissions: strings(&["account.read"]),
            rate_limit: Some(2),
            ..NewApiKey::default()
        },
    )
    .await?;

    app.get("/api/v1/client/account")
        .token(&token)
        .await
        .assert_ok()
        .assert_header("x-ratelimit-limit", "2")
        .assert_header("x-ratelimit-remaining", "1");
    app.get("/api/v1/client/account")
        .token(&token)
        .await
        .assert_ok()
        .assert_header("x-ratelimit-remaining", "0");
    app.get("/api/v1/client/account")
        .token(&token)
        .header("X-Request-Id", "trace-429")
        .await
        .assert_too_many_requests()
        .assert_header_present("retry-after")
        .assert_header("x-request-id", "trace-429")
        .assert_json_path("errors.0.code", "TooManyRequestsHttpException")
        .assert_json_path("errors.0.detail", "Rate limit exceeded for this API key.");

    Ok(())
}

// ---------------------------------------------------------------- permissions

#[laravel::test]
async fn endpoints_require_their_permission(app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let (_, token) = client_key(&user, &["server.read"]).await?;

    app.get("/api/v1/client/account")
        .token(&token)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "AuthorizationException")
        .assert_json_path(
            "message",
            "This API key does not have the required permission (account.read).",
        );

    // The permission matrix needs only a valid key.
    let response = app.get("/api/v1/client/permissions").token(&token).await;
    response
        .assert_ok()
        .assert_json_path("object", "permission_matrix")
        .assert_json_path("attributes.client.groups.0.id", "account")
        .assert_json_path("attributes.client.wildcards.0", "*");
    let available = response.json()["attributes"]["client"]["available"].clone();
    assert!(available.as_array().unwrap().contains(&json!("control.reinstall")));

    let (_, wildcard) = client_key(&user, &["account.*"]).await?;
    app.get("/api/v1/client/account").token(&wildcard).await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn key_settings_are_normalized(_app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let (key, token) = issue(
        &user,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "  Spaced  ".to_owned(),
            permissions: strings(&["account.read", "account.read", "admin.users.read", "bogus"]),
            allowed_ips: Some(strings(&[" 10.0.0.1 ", "", "10.0.0.1"])),
            allowed_servers: Some(vec![5, 0, 5, -2]),
            ..NewApiKey::default()
        },
    )
    .await?;

    assert!(token.starts_with("skp_c_"));
    assert_eq!(api_keys::parse_token(&token).unwrap().identifier, key.identifier);
    assert_eq!(
        key.token_hash,
        sha256_hex(api_keys::parse_token(&token).unwrap().secret.as_bytes())
    );
    assert_eq!(key.name, "Spaced");
    assert_eq!(key.permission_list(), strings(&["account.read"]));
    assert_eq!(key.allowed_ips, Some(json!(["10.0.0.1"])));
    assert_eq!(key.allowed_servers, Some(json!([5])));
    assert!(key.masked_token().ends_with("_••••••••"));

    let refused = api_keys::create(
        &user,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "None".to_owned(),
            permissions: strings(&["bogus"]),
            ..NewApiKey::default()
        },
    )
    .await?;
    assert_eq!(refused.unwrap_err(), "At least one valid permission must be selected.");
    assert_eq!(
        api_keys::create(&user, "other", NewApiKey::default())
            .await?
            .unwrap_err(),
        "Invalid API key type."
    );

    let updated = api_keys::update(
        &key,
        ApiKeyChanges {
            name: Some(" Renamed ".to_owned()),
            allowed_ips: Some(None),
            rate_limit: Some(Some(10)),
            ..ApiKeyChanges::default()
        },
    )
    .await?
    .unwrap();
    assert_eq!(updated.name, "Renamed");
    assert_eq!(updated.allowed_ips, None);
    assert_eq!(updated.rate_limit, Some(10));
    assert!(
        api_keys::update(
            &key,
            ApiKeyChanges {
                permissions: Some(strings(&["bogus"])),
                ..ApiKeyChanges::default()
            },
        )
        .await?
        .is_err()
    );

    // Deleting a key deletes its descendants.
    let (child, _) = issue(
        &user,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "Child".to_owned(),
            permissions: strings(&["account.read"]),
            parent_id: Some(key.id),
            ..NewApiKey::default()
        },
    )
    .await?;
    api_keys::delete(&key).await?;
    assert!(ApiKey::find(key.id).await?.is_none());
    assert!(ApiKey::find(child.id).await?.is_none());

    let (first, _) = client_key(&user, &["*"]).await?;
    let (second, _) = client_key(&user, &["*"]).await?;
    let stranger = app::testing::user().await?;
    assert_eq!(api_keys::bulk_delete(&[first.id, second.id], Some(&stranger)).await?, 0);
    assert_eq!(
        api_keys::bulk_delete(&[first.id, second.id, first.id], Some(&user)).await?,
        2
    );
    assert_eq!(api_keys::bulk_delete(&[], None).await?, 0);

    Ok(())
}
