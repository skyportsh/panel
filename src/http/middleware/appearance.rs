use laravel::http::{Next, Request, Response, middleware};

/// The light/dark preference the front end stores in the unencrypted `appearance` cookie, for the
/// root view to apply before the page paints.
pub fn appearance(request: &Request) -> String {
    match request.cookie("appearance").as_deref() {
        Some(value @ ("light" | "dark" | "system")) => value.to_owned(),
        _ => "system".to_owned(),
    }
}

#[middleware]
pub async fn handle_appearance(request: Request, next: Next) -> Response {
    laravel::view::share("appearance", appearance(&request));

    next.run(request).await
}
