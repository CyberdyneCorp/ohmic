//! Checks that every request passes before anything else looks at it.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::App;
use crate::error::ApiError;

/// Longest time until the answer to a request must begin. This ends requests
/// whose body arrives a byte at a time.
const PATIENCE: Duration = Duration::from_secs(60);

/// Paths that answer without a token. They say nothing about jobs.
const PUBLIC: [&str; 2] = ["/v1/health", "/v1/openapi.json"];

pub(crate) async fn guard(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let origin = request.headers().get(header::ORIGIN).cloned();
    let mut response = match admit(&app, &request) {
        Err(error) => error.into_response(),
        // A browser asks before it sends a request with a token or JSON.
        Ok(()) if request.method() == Method::OPTIONS && origin.is_some() => {
            preflight().into_response()
        }
        Ok(()) => match tokio::time::timeout(PATIENCE, next.run(request)).await {
            Ok(response) => response,
            Err(_) => {
                let message = "the request took too long";
                ApiError::new(StatusCode::REQUEST_TIMEOUT, "timeout", message).into_response()
            }
        },
    };
    let headers = response.headers_mut();
    let mut set = |name: HeaderName, value| headers.insert(name, HeaderValue::from_static(value));
    set(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(header::CACHE_CONTROL, "no-store");
    if !app.config.origins.is_empty() {
        set(header::VARY, "Origin");
        if let Some(origin) = origin.filter(|origin| is_allowed(&app, origin)) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        }
    }
    response
}

fn is_allowed(app: &App, origin: &HeaderValue) -> bool {
    app.config.origins.iter().any(|allowed| allowed.as_bytes() == origin.as_bytes())
}

fn preflight() -> impl IntoResponse {
    let headers = [
        (header::ACCESS_CONTROL_ALLOW_METHODS, "GET, POST, DELETE"),
        (header::ACCESS_CONTROL_ALLOW_HEADERS, "authorization, content-type, last-event-id"),
        (header::ACCESS_CONTROL_MAX_AGE, "600"),
    ];
    (StatusCode::NO_CONTENT, headers)
}

fn admit(app: &App, request: &Request) -> Result<(), ApiError> {
    let headers = request.headers();
    let refuse = |code, message: &str| Err(ApiError::new(StatusCode::FORBIDDEN, code, message));
    // Another web page in the user's browser can send requests to this computer.
    if headers.get(header::ORIGIN).is_some_and(|origin| !is_allowed(app, origin)) {
        return refuse("origin", "web pages of this origin may not use the server");
    }
    let Some(token) = &app.config.token else {
        // A page can also give its own name the address of this computer.
        if app.config.address.ip().is_loopback() && !names_this_computer(headers) {
            return refuse("host", "without a token, use the server as localhost or 127.0.0.1");
        }
        return Ok(());
    };
    if PUBLIC.contains(&request.uri().path()) || request.method() == Method::OPTIONS {
        return Ok(());
    }
    if bearer(headers).is_some_and(|given| token.matches(given)) {
        return Ok(());
    }
    let message = "send the token as `Authorization: Bearer ...`";
    Err(ApiError::new(StatusCode::UNAUTHORIZED, "token", message))
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let (scheme, token) = headers.get(header::AUTHORIZATION)?.to_str().ok()?.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then(|| token.trim())
}

/// Whether the `Host` header is a name of this computer that no other page can
/// claim.
fn names_this_computer(headers: &HeaderMap) -> bool {
    let Some(host) = headers.get(header::HOST).and_then(|host| host.to_str().ok()) else {
        return false;
    };
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(""),
        None => host.rsplit_once(':').map_or(host, |(name, _)| name),
    };
    name.eq_ignore_ascii_case("localhost")
        || name.parse::<IpAddr>().is_ok_and(|address| address.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_computer_passes_as_host() {
        for (host, good) in [
            ("localhost", true),
            ("LOCALHOST:8088", true),
            ("127.0.0.1:8088", true),
            ("[::1]:8088", true),
            ("[::1]", true),
            ("evil.example:8088", false),
            ("localhost.evil.example", false),
            ("127.0.0.1.evil.example:80", false),
            ("192.168.1.2:8088", false),
            ("", false),
        ] {
            let headers = HeaderMap::from_iter([(header::HOST, host.parse().unwrap())]);
            assert_eq!(names_this_computer(&headers), good, "{host}");
        }
        assert!(!names_this_computer(&HeaderMap::new()));
    }
}
