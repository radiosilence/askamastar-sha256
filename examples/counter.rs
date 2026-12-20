use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use askama::Template;
use askama_datastar::{Html, events};
use axum::{Router, extract::State, http::StatusCode, response::Response, routing::get};

#[derive(Template)]
#[template(ext = "html", source = r#"<p id="count">{{ n }}</p>"#)]
struct Count {
    n: u64,
}

#[derive(Template)]
#[template(path = "counter.html")]
struct Page {
    actions: Actions,
    script: String,
    count: Html,
}

type Counter = Arc<AtomicU64>;

askamastar::actions! { Actions(Counter) { increment => "/increment" } }

async fn page(State(counter): State<Counter>) -> Result<Html, StatusCode> {
    let count = render(&Count {
        n: counter.load(Ordering::Relaxed),
    })?;
    render(&Page {
        script: Actions::script(),
        actions: Actions::ALL,
        count,
    })
}

async fn increment(State(counter): State<Counter>) -> Result<Response, StatusCode> {
    let n = counter.fetch_add(1, Ordering::Relaxed) + 1;
    Ok(events([render(&Count { n })?.patch().into()]))
}

fn render(template: &impl Template) -> Result<Html, StatusCode> {
    Html::render(template).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

fn app() -> Router {
    Actions::router()
        .route("/", get(page))
        .with_state(Counter::default())
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let app = app();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    axum::serve(listener, app).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use tower::ServiceExt;

    async fn body(response: Response) -> String {
        assert_eq!(response.status(), StatusCode::OK);
        String::from_utf8(
            to_bytes(response.into_body(), 100_000)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn counter_round_trip() {
        let app = app();
        let get = |path: &str| {
            app.clone()
                .oneshot(Request::get(path).body(Body::empty()).unwrap())
        };
        let page = body(get("/").await.unwrap()).await;
        assert!(page.contains(r#"data-askamastar="increment""#));
        assert!(page.contains(&Actions::script()));
        let js = body(get(&Actions::script()).await.unwrap()).await;
        assert!(js.contains("['increment', '/increment']"));
        assert!(
            body(get("/askamastar/datastar.js").await.unwrap())
                .await
                .contains("Datastar")
        );
        let post = Request::post("/increment");
        let denied = app
            .clone()
            .oneshot(post.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(denied.status(), StatusCode::FORBIDDEN);
        let request = Request::post("/increment")
            .header("Datastar-Request", "true")
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        let patch = body(response).await;
        assert!(patch.contains("datastar-patch-elements"));
        let count = r#"<p id="count">1</p>"#;
        assert!(patch.contains(count));
        assert!(body(get("/").await.unwrap()).await.contains(count));
    }
}
