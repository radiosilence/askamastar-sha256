//! A browser with a page open, as far as a server can tell.

use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use axum::response::Response;
use futures_util::StreamExt as _;
use tower::ServiceExt as _;

pub async fn ask(app: &Router, address: &str, headers: &[(&str, &str)]) -> Response {
    let mut request = Request::get(address);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request.body(Body::empty()).unwrap();
    app.clone().oneshot(request).await.unwrap()
}

pub async fn text(response: Response) -> String {
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    String::from_utf8(body.to_vec()).unwrap()
}

pub const IN_PLACE: (&str, &str) = ("datastar-request", "true");

/// The stream of the page at `address`, for a page that has `version` of it.
pub struct Following(pub axum::body::BodyDataStream);

impl Following {
    pub async fn of(app: &Router, address: &str, version: &str) -> Self {
        let response = ask(app, address, &[IN_PLACE, ("last-event-id", version)]).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        Self(response.into_body().into_data_stream())
    }

    /// What it says next, or nothing if it is quiet for a second: every event of a change, the last of which has the
    /// version.
    pub async fn next(&mut self) -> Option<String> {
        let mut said = String::new();
        loop {
            let next = tokio::time::timeout(Duration::from_secs(1), self.0.next()).await;
            let bytes = next.ok()??.unwrap();
            said.push_str(std::str::from_utf8(&bytes).unwrap());
            if said.contains("\nid: ") || said.contains("data-go=") || said.starts_with(':') {
                return Some(said);
            }
        }
    }
}

/// What the page says its version is.
pub fn version(page: &str) -> &str {
    let (_, rest) = page.split_once("data-seen=\"").unwrap();
    rest.split_once('"').unwrap().0
}

/// Posts `form`.
pub async fn send(app: &Router, action: &str, form: &str, headers: &[(&str, &str)]) -> Response {
    let mut request = Request::post(action);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(form.to_owned()))
        .unwrap();
    app.clone().oneshot(request).await.unwrap()
}
