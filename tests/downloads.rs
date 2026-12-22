//! The downloads example, end to end: what a queue that moves by itself asks of a page.

#[path = "../examples/downloads/main.rs"]
#[expect(dead_code, reason = "the example's own `main`, and what it starts")]
mod downloads;

mod client;

use axum::Router;
use axum::http::StatusCode;
use axum::response::Response;
use client::{Following, ask, text, version};
use downloads::Jobs;

fn queue() -> (Jobs, Router) {
    let jobs = Jobs::default();
    (jobs.clone(), downloads::app(jobs))
}

async fn page(app: &Router, address: &str) -> String {
    text(ask(app, address, &[]).await).await
}

/// Posts `form` from the page at `from`.
async fn send(app: &Router, action: &str, form: &str, from: &str) -> Response {
    let from = format!("http://localhost{from}");
    let headers = [("sec-fetch-site", "same-origin"), ("referer", &*from)];
    client::send(app, action, form, &headers).await
}

fn location(response: &Response) -> &str {
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    response.headers()["location"].to_str().unwrap()
}

const LINK: &str = "link=https%3A%2F%2Fexample.org%2Fbooks%2Femma";

#[tokio::test]
async fn a_download_goes_from_a_link_to_a_file() {
    let (jobs, app) = queue();
    assert_eq!(location(&send(&app, "/downloads", LINK, "/").await), "/");
    let list = page(&app, "/").await;
    assert!(list.contains("(1) Downloads</title>"), "{list}");
    assert!(list.contains(">Emma</a>") && list.contains("Which format?"));

    send(&app, "/downloads/1/format", "format=epub", "/").await;
    jobs.tick().await;
    assert!(page(&app, "/").await.contains("0 of 3 MB"));
    jobs.tick().await;
    let detail = page(&app, "/downloads/1").await;
    assert!(detail.contains("Emma.epub") && detail.contains("<li>Finished</li>"));
}

#[tokio::test]
async fn progress_sends_only_what_moved() {
    let (jobs, app) = queue();
    send(&app, "/downloads", LINK, "/").await;
    send(&app, "/downloads/1/format", "format=pdf", "/").await;
    jobs.tick().await;

    let list = page(&app, "/").await;
    let mut following = Following::of(&app, "/", version(&list)).await;
    jobs.tick().await;
    let sent = following.next().await.unwrap();
    assert!(sent.contains("<li id=\"job-1\">") && sent.contains("4 of 90 MB"));
    for still in [
        "id=\"under-way\"",
        "id=\"overall\"",
        "id=\"attention\"",
        "<title",
        "class=\"add\"",
    ] {
        assert!(!sent.contains(still), "{still} has not changed: {sent}");
    }

    let detail = page(&app, "/downloads/1").await;
    let mut following = Following::of(&app, "/downloads/1", version(&detail)).await;
    jobs.tick().await;
    let sent = following.next().await.unwrap();
    assert!(
        sent.contains("<title id=\"title\">8% Emma</title>"),
        "{sent}"
    );
    assert!(!sent.contains("id=\"history\""), "{sent}");
}

#[tokio::test]
async fn an_action_leaves_the_person_where_they_were() {
    let (jobs, app) = queue();
    let id = jobs.add("https://example.org/books/emma").await.unwrap();
    for from in ["/?q=em&page=2", "/downloads/1"] {
        for what in ["cancel", "retry"] {
            let answer = send(&app, &format!("/downloads/{id}/{what}"), "", from).await;
            assert_eq!(location(&answer), from);
        }
    }
    // Its own page is gone, so there is no going back to it.
    let answer = send(&app, "/downloads/1/remove", "", "/downloads/1").await;
    assert_eq!(location(&answer), "/");
}

#[tokio::test]
async fn a_link_that_cannot_be_added_is_explained() {
    let (_, app) = queue();
    let answer = send(&app, "/downloads", "link=emma+%22%3E", "/").await;
    assert_eq!(location(&answer), "/?refused=emma+%22%3E");
    let explained = page(&app, location(&answer)).await;
    assert!(explained.contains("That is not a link."), "{explained}");
    assert!(
        explained.contains(r#"value="emma &#34;&#62;""#),
        "{explained}"
    );

    send(&app, "/downloads", LINK, "/").await;
    let again = send(&app, "/downloads", LINK, "/").await;
    let explained = page(&app, location(&again)).await;
    assert!(explained.contains("in the list already</a>"), "{explained}");
}

#[tokio::test]
async fn what_cannot_be_done_is_not_there() {
    let (_, app) = queue();
    let answer = send(&app, "/downloads/1/explode", "", "/").await;
    assert_eq!(answer.status(), StatusCode::NOT_FOUND);
    let answer = send(&app, "/downloads/1/format", "format=vinyl", "/").await;
    assert_eq!(answer.status(), StatusCode::UNPROCESSABLE_ENTITY);
}
