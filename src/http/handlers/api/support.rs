//! The response helpers of the PHP panel's `Api\V1\Concerns\FormatsApiResponses`: list envelopes
//! with offset, cursor or no pagination, empty and error responses, and the `per_page` and
//! `include` query parameters.
//!
//! A list handler builds a query, hands it to [`paginate_query`] and passes the page to
//! [`collection_response`] with the object name and a transformer:
//!
//! ```ignore
//! let page = paginate_query(ApiKey::query().order_by(ApiKey::id.desc()), &request).await?;
//! Ok(collection_response(page, "api_key", |key| api_key_attributes(key, None, None), None))
//! ```
//!
//! Cursors are Laravel's: URL-safe base64 of a JSON object holding the ordered columns and
//! `_pointsToNextItems`, so a cursor the PHP panel issued for the same ordering keeps working.

use laravel::db::Builder;
use laravel::model::Model;
use laravel::pagination::{CursorPaginator, Paginator};
use laravel::prelude::*;
use serde_json::{Map, Value, json};

use crate::config::api::{DEFAULT_PER_PAGE, MAX_PER_PAGE};

/// The items of a list response: a page of an offset (`?page=`) or cursor (`?cursor=`)
/// pagination, or a plain list.
pub enum Listing<T> {
    Offset(Paginator<T>),
    Cursor(CursorPaginator<T>),
    Plain(Vec<T>),
}

impl<T> From<Vec<T>> for Listing<T> {
    fn from(items: Vec<T>) -> Self {
        Self::Plain(items)
    }
}

/// The first value of a query string parameter, as PHP's `$request->query($name)` reads it.
pub fn query_param(request: &Request, name: &str) -> Option<String> {
    url::form_urlencoded::parse(request.uri().query().unwrap_or_default().as_bytes())
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
}

/// Whether a query parameter is present and not blank (`$request->filled($name)`).
pub fn query_filled(request: &Request, name: &str) -> Option<String> {
    query_param(request, name).filter(|value| !value.trim().is_empty())
}

/// PHP's `intval` of a string: its leading integer, or 0.
fn php_intval(text: &str) -> i64 {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let digits: String = digits.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<i64>().map_or(0, |value| sign * value)
}

/// `?per_page=`, from 1 to `MAX_PER_PAGE`, `DEFAULT_PER_PAGE` when missing. Like PHP's
/// `$request->integer('per_page')`, a value that isn't a number counts as 0, so as 1.
pub fn bounded_per_page(request: &Request) -> u64 {
    let requested = query_param(request, "per_page").map_or(DEFAULT_PER_PAGE, |value| php_intval(&value));
    requested.clamp(1, MAX_PER_PAGE.max(DEFAULT_PER_PAGE)) as u64
}

/// The relations `?include=a,b` asks for, of the `allowed` ones, in the order of `allowed`.
pub fn requested_includes(request: &Request, allowed: &[&'static str]) -> Vec<&'static str> {
    let Some(raw) = query_filled(request, "include") else {
        return Vec::new();
    };
    let requested: Vec<&str> = raw.split(',').map(str::trim).collect();
    allowed
        .iter()
        .copied()
        .filter(|name| requested.contains(name))
        .collect()
}

/// Whether the request asks for cursor pagination: `?pagination=cursor` or a filled `?cursor=`.
pub fn wants_cursor(request: &Request) -> bool {
    query_param(request, "pagination").as_deref() == Some("cursor") || query_filled(request, "cursor").is_some()
}

/// `paginateQuery`: one page of `query` with [`bounded_per_page`] items, by cursor when
/// [`wants_cursor`], else by `?page=`; the page links keep the request's query string. A cursor
/// page orders by the query's `order_by` (its primary key when it has none), which must be
/// non-nullable columns.
pub async fn paginate_query<M: Model + Send + 'static>(
    query: Builder<M>,
    request: &Request,
) -> laravel::Result<Listing<M>> {
    let per_page = bounded_per_page(request);
    if wants_cursor(request) {
        return Ok(Listing::Cursor(
            query.cursor_paginate(per_page).await?.with_query_string(),
        ));
    }

    Ok(Listing::Offset(query.paginate(per_page).await?.with_query_string()))
}

/// `collectionResponse`: `{"object": "list", "data": [{"object", "attributes"}..], "meta"}` with
/// `meta.pagination` describing the listing, after any `meta` the handler adds.
pub fn collection_response<T>(
    items: impl Into<Listing<T>>,
    object: &str,
    transform: impl Fn(&T) -> Value,
    meta: Option<Map<String, Value>>,
) -> Response {
    let wrap = |items: &[T]| -> Vec<Value> {
        items
            .iter()
            .map(|item| json!({ "object": object, "attributes": transform(item) }))
            .collect()
    };
    let (data, pagination) = match items.into() {
        Listing::Offset(page) => {
            let data = wrap(page.items());
            let pagination = json!({
                "mode": "offset",
                "total": page.total(),
                "count": data.len(),
                "per_page": page.per_page(),
                "current_page": page.current_page(),
                "total_pages": page.last_page(),
                "links": { "next": page.next_page_url(), "previous": page.previous_page_url() },
            });
            (data, pagination)
        }
        Listing::Cursor(page) => {
            let data = wrap(page.items());
            let pagination = json!({
                "mode": "cursor",
                "count": data.len(),
                "per_page": page.per_page(),
                "next_cursor": page.next_cursor(),
                "previous_cursor": page.previous_cursor(),
                "has_more_pages": page.has_more_pages(),
                "links": { "next": page.next_page_url(), "previous": page.previous_page_url() },
            });
            (data, pagination)
        }
        Listing::Plain(items) => {
            let data = wrap(&items);
            let pagination = json!({ "mode": "collection", "total": data.len(), "count": data.len() });
            (data, pagination)
        }
    };

    let mut meta = meta.unwrap_or_default();
    meta.insert("pagination".to_owned(), pagination);
    Json(json!({ "object": "list", "data": data, "meta": meta })).into_response()
}

/// `emptyResponse`: `204 No Content`.
pub fn empty_response() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

/// `errorResponse`: the API's error body with one error, naming the input field it concerns when
/// `field` is given (`errors.0.source.field`).
pub fn error_response(code: &str, status: StatusCode, detail: &str, field: Option<&str>) -> Response {
    let mut error = json!({ "code": code, "status": status.as_str(), "detail": detail });
    if let Some(field) = field {
        error["source"] = json!({ "field": field });
    }
    (status, Json(json!({ "message": detail, "errors": [error] }))).into_response()
}

/// A `404` with PHP's message for a record that doesn't exist or isn't the caller's.
pub fn not_found(message: &str) -> laravel::Error {
    laravel::abort_with(404, message)
}

/// A `403` with a message, as PHP's `abort_unless(.., 403, $message)`.
pub fn forbidden(message: impl Into<String>) -> laravel::Error {
    laravel::abort_with(403, message.into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn intval_reads_the_leading_integer() {
        assert_eq!(super::php_intval("10"), 10);
        assert_eq!(super::php_intval(" 7abc"), 7);
        assert_eq!(super::php_intval("-3"), -3);
        assert_eq!(super::php_intval("+4"), 4);
        assert_eq!(super::php_intval("abc"), 0);
        assert_eq!(super::php_intval(""), 0);
    }
}
