//! The notes example, end to end: one page asked for by a browser, in place, and as a stream of its changes.

#[path = "../examples/notes.rs"]
#[expect(dead_code, reason = "the example's own `main`")]
mod notes;

use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use axum::response::Response;
use futures_util::StreamExt as _;
use notes::Notes;
use tower::ServiceExt as _;

async fn board(texts: &[&str]) -> (Notes, Router) {
    let notes = Notes::default();
    for text in texts {
        notes.add(text).await;
    }
    (notes.clone(), notes::app(notes))
}

async fn ask(app: &Router, address: &str, headers: &[(&str, &str)]) -> Response {
    let mut request = Request::get(address);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request.body(Body::empty()).unwrap();
    app.clone().oneshot(request).await.unwrap()
}

async fn text(response: Response) -> String {
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    String::from_utf8(body.to_vec()).unwrap()
}

const IN_PLACE: (&str, &str) = ("datastar-request", "true");

/// The stream of the page at `address`, for a page that has `version` of it.
struct Following(axum::body::BodyDataStream);

impl Following {
    async fn of(app: &Router, address: &str, version: &str) -> Self {
        let response = ask(app, address, &[IN_PLACE, ("last-event-id", version)]).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        Self(response.into_body().into_data_stream())
    }

    /// What it says next, or nothing if it is quiet for a second.
    async fn next(&mut self) -> Option<String> {
        let next = tokio::time::timeout(Duration::from_secs(1), self.0.next()).await;
        let bytes = next.ok()??.unwrap();
        Some(String::from_utf8(bytes.to_vec()).unwrap())
    }
}

fn version(page: &str) -> &str {
    let (_, rest) = page.split_once("data-seen=\"").unwrap();
    rest.split_once('"').unwrap().0
}

#[tokio::test]
async fn a_page_is_the_same_however_it_is_asked_for() {
    let (_, app) = board(&["moss", "fern"]).await;
    let whole = text(ask(&app, "/?q=moss", &[]).await).await;
    let in_place = text(ask(&app, "/?q=moss&datastar=%7B%7D", &[IN_PLACE]).await).await;
    assert_eq!(whole, in_place);
    assert!(whole.contains(">moss</a>") && !whole.contains(">fern</a>"));
    assert!(whole.contains(r#"name="q" value="moss""#), "{whole}");
    assert!(whole.contains(r#"data-at="/?q=moss""#), "{whole}");
}

#[tokio::test]
async fn a_page_that_is_not_there_is_the_browsers_to_show() {
    let (_, app) = board(&[]).await;
    let whole = ask(&app, "/notes/7", &[]).await;
    assert_eq!(whole.status(), StatusCode::NOT_FOUND);
    let in_place = ask(&app, "/notes/7?datastar=%7B%7D", &[IN_PLACE]).await;
    assert_eq!(in_place.status(), StatusCode::OK);
    let in_place = text(in_place).await;
    assert!(in_place.contains(r#"data-go="/notes/7""#), "{in_place}");
}

#[tokio::test]
async fn an_open_page_is_sent_only_what_changed() {
    let (notes, app) = board(&["moss"]).await;
    let page = text(ask(&app, "/", &[]).await).await;
    assert!(page.contains(" data-live "), "{page}");
    let mut following = Following::of(&app, "/", version(&page)).await;
    assert_eq!(following.next().await, None, "it has the page already");

    notes.add("fern").await;
    let sent = following.next().await.unwrap();
    assert!(sent.contains("id=\"list\"") && sent.contains(">fern</a>"));
    assert!(sent.contains("id=\"nav\"") && sent.contains("<span>2</span>"));
    assert!(!sent.contains("<form"), "the rest is as it was: {sent}");

    let now = text(ask(&app, "/", &[]).await).await;
    let id = format!("id: {}\n", version(&now));
    assert!(sent.contains(&id), "it now has the page as it is: {sent}");
}

#[tokio::test]
async fn a_change_the_page_does_not_show_is_not_sent() {
    let (notes, app) = board(&["moss"]).await;
    let page = text(ask(&app, "/?q=moss", &[]).await).await;
    let mut following = Following::of(&app, "/?q=moss", version(&page)).await;
    notes.add("fern").await;
    let sent = following.next().await.unwrap();
    assert!(sent.contains("<span>2</span>"), "{sent}");
    assert!(
        !sent.contains("id=\"list\""),
        "the search is the same: {sent}"
    );
}

#[tokio::test]
async fn a_page_that_missed_something_is_brought_up_to_date() {
    let (notes, app) = board(&["moss"]).await;
    let page = text(ask(&app, "/", &[]).await).await;
    notes.add("fern").await;
    let mut following = Following::of(&app, "/", version(&page)).await;
    let sent = following.next().await.unwrap();
    assert!(sent.contains(">fern</a>") && sent.contains("</body>"));
}

/// The stream ends rather than saying so: the page may be open for whoever deleted the note, who is about to be answered
/// with a redirect.
#[tokio::test]
async fn an_open_page_that_is_gone_is_loaded_whole_when_it_asks_again() {
    let (notes, app) = board(&["moss"]).await;
    let page = text(ask(&app, "/notes/0", &[]).await).await;
    let mut following = Following::of(&app, "/notes/0", version(&page)).await;
    notes.delete(0).await;
    let next = tokio::time::timeout(Duration::from_secs(5), following.0.next()).await;
    assert!(next.expect("the stream ends").is_none());

    let mut following = Following::of(&app, "/notes/0", version(&page)).await;
    let sent = following.next().await.unwrap();
    assert!(sent.contains(r#"data-go="/notes/0""#), "{sent}");
}

#[tokio::test]
async fn an_action_leads_to_a_page_with_or_without_scripts() {
    let (_, app) = board(&[]).await;
    for headers in [&[][..], &[IN_PLACE]] {
        let mut request = Request::post("/notes");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request
            .header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from("text=moss"))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()["location"], "/");
    }
    let page = text(ask(&app, "/", &[]).await).await;
    assert_eq!(page.matches(">moss</a>").count(), 2);
}

#[tokio::test]
async fn a_link_says_where_it_leads_from_here() {
    let (_, app) = board(&["moss"]).await;
    let nav = |page: &str| page.split_once("<nav id=\"nav\">").unwrap().1[..80].to_owned();
    let board = nav(&text(ask(&app, "/", &[]).await).await);
    assert!(
        board.starts_with(r#"<a href="/" data-visit aria-current="page">"#),
        "{board}"
    );
    let searched = nav(&text(ask(&app, "/?q=m", &[]).await).await);
    assert!(searched.contains(r#"aria-current="true""#), "{searched}");
    let note = nav(&text(ask(&app, "/notes/0", &[]).await).await);
    assert!(!note.contains("aria-current"), "{note}");
}

/// Datastar runs its attributes as script, so what a person typed must reach none of them.
#[tokio::test]
async fn no_text_reaches_an_expression() {
    let hostile = r#"');alert(1)//"><b>"#;
    let (_, app) = board(&[hostile]).await;
    let address = "/?q=%27%29%3Balert%281%29%2F%2F%22%3E%3Cb%3E";
    let page = text(ask(&app, address, &[]).await).await;
    assert!(page.contains("alert"), "the note and the search are shown");
    for attribute in page.split(" data-").skip(1) {
        let is_script = ["init", "on:", "on-"]
            .iter()
            .any(|s| attribute.starts_with(s));
        let value = attribute.split('"').nth(1).unwrap_or_default();
        assert!(!(is_script && value.contains("alert")), "{attribute}");
    }
    assert!(!page.contains("<b>"), "{page}");
}
