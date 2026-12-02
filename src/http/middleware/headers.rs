use laravel::http::{Next, Request, Response, middleware};

/// The PHP panel's `SecureHeaders`: a strict CSP whose scripts need the request's nonce, which
/// `vite(...)` tags and the root view's inline script carry.
#[middleware]
pub async fn secure_headers(request: Request, next: Next) -> Response {
    let nonce = crate::support::random::alphanumeric(40);
    laravel::view::use_csp_nonce(&nonce);
    let secure = request.is_secure();

    let response = next.run(request).await;
    let response = response
        .with_header("content-security-policy", content_security_policy(&nonce))
        .with_header("permissions-policy", "camera=(), geolocation=(), microphone=()")
        .with_header("referrer-policy", "strict-origin-when-cross-origin")
        .with_header("x-content-type-options", "nosniff")
        .with_header("x-frame-options", "DENY");

    if secure {
        response.with_header("strict-transport-security", "max-age=31536000; includeSubDomains")
    } else {
        response
    }
}

pub fn content_security_policy(nonce: &str) -> String {
    [
        "default-src 'self'".to_owned(),
        format!("script-src 'self' 'nonce-{nonce}'"),
        "style-src 'self' 'unsafe-inline' https://fonts.bunny.net https://fonts.googleapis.com".to_owned(),
        "font-src 'self' data: https://fonts.bunny.net https://fonts.gstatic.com".to_owned(),
        "img-src 'self' data: blob: https://i.ibb.co".to_owned(),
        "connect-src 'self' ws: wss:".to_owned(),
        "base-uri 'self'".to_owned(),
        "form-action 'self'".to_owned(),
        "frame-ancestors 'none'".to_owned(),
        "object-src 'none'".to_owned(),
    ]
    .join("; ")
}
