//! What askamastar costs beside the same page wired to Datastar by hand.
//!
//! `cargo bench`. The page is the downloads example's list, whose progress moves at every change, and nothing else on it
//! does. By hand it is drawn two ways: `<main>` again at every change, which is the simple way and never wrong, and the
//! one section that somebody has worked out can have changed, which is the least that could be sent.
//!
//! Both are asked in process on one thread, with tokio's clock stopped, so the times are of the work alone: no network,
//! and none of the waiting that keeps an open page to four updates a second. Each is that of the fastest round of
//! many, since whatever else the machine is doing can only add to it.

#[path = "../examples/downloads/main.rs"]
#[expect(dead_code, reason = "the example's own `main`, and what it starts")]
mod downloads;

use std::io::Write as _;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use askama::Template;
use askama_datastar::{Html, Pace, paced, stream};
use askamastar::watch;
use axum::Router;
use axum::body::{Body, BodyDataStream, to_bytes};
use axum::extract::{Path, State};
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use downloads::Jobs;
use downloads::jobs::{self, Job};
use futures_util::StreamExt as _;
use tower::ServiceExt as _;

const VIEWERS: u32 = 200;
const CHANGES: u32 = 40;
const ROUNDS: u32 = 100;
const LOADS: u32 = 50;

// By hand.

#[derive(Template)]
#[template(path = "bench/plain.html", blocks = ["main", "under_way"])]
struct Plain {
    attention: Vec<Job>,
    under_way: Vec<Job>,
    settled: Vec<Job>,
}

impl Plain {
    async fn load(jobs: &Jobs) -> Self {
        let (mut attention, mut under_way, mut settled) = (Vec::new(), Vec::new(), Vec::new());
        for job in jobs.all().await {
            match job.state {
                jobs::State::Choosing | jobs::State::Failed => attention.push(job),
                jobs::State::Waiting | jobs::State::Running => under_way.push(job),
                jobs::State::Cancelled | jobs::State::Done => settled.push(job),
            }
        }
        settled.reverse();
        settled.truncate(8);
        Self {
            attention,
            under_way,
            settled,
        }
    }
}

async fn page(State(jobs): State<Jobs>) -> Response {
    let html = Plain::load(&jobs).await.render().expect("it draws");
    Html::trusted(html).into_response()
}

fn follow(jobs: Jobs, draw: fn(&Plain) -> askama::Result<String>) -> Response {
    let changes = paced(watch(jobs.changes()), Pace::default());
    stream(changes.then(move |()| {
        let jobs = jobs.clone();
        async move {
            let html = draw(&Plain::load(&jobs).await).expect("it draws");
            Html::trusted(html).patch()
        }
    }))
}

async fn follow_main(State(jobs): State<Jobs>) -> Response {
    follow(jobs, |page| page.as_main().render())
}

async fn follow_section(State(jobs): State<Jobs>) -> Response {
    follow(jobs, |page| page.as_under_way().render())
}

/// The page's stream draws what it did.
async fn cancel(State(jobs): State<Jobs>, Path(id): Path<u32>) -> StatusCode {
    jobs.cancel(id).await;
    StatusCode::NO_CONTENT
}

fn plain(jobs: Jobs) -> Router {
    Router::new()
        .route("/", get(page))
        .route("/main", get(follow_main))
        .route("/section", get(follow_section))
        .route("/downloads/{id}/cancel", post(cancel))
        .with_state(jobs)
}

// Asking.

async fn queue() -> Jobs {
    let jobs = Jobs::sample().await;
    for link in ["maps/survey.zip", "maps/coast.zip"] {
        let id = jobs.add(&format!("https://example.org/{link}")).await;
        id.expect("it is not there yet");
    }
    // Until only those two are running, and each has further to go than there are changes.
    for id in [4, 5, 6] {
        jobs.cancel(id).await;
    }
    jobs.tick().await;
    jobs
}

async fn ask(app: &Router, method: &str, address: &str, headers: &[(&str, &str)]) -> Response {
    let mut request = Request::builder().method(method).uri(address);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request.body(Body::empty()).expect("a request");
    app.clone().oneshot(request).await.expect("an answer")
}

async fn body(response: Response) -> Vec<u8> {
    let body = to_bytes(response.into_body(), usize::MAX).await;
    body.expect("a body").to_vec()
}

async fn next(stream: &mut BodyDataStream) -> Vec<u8> {
    loop {
        let sent = stream.next().await.expect("it is open").expect("bytes");
        // Not a heartbeat.
        if !sent.starts_with(b":") {
            return sent.to_vec();
        }
    }
}

/// The time to load the page.
async fn loads(app: &Router) -> Duration {
    let mut fastest = Duration::MAX;
    for _ in 0..ROUNDS {
        let start = Instant::now();
        for _ in 0..LOADS {
            body(ask(app, "GET", "/", &[]).await).await;
        }
        fastest = fastest.min(start.elapsed() / LOADS);
    }
    fastest
}

/// What one viewer is sent for a change, and the time that takes.
async fn updates(
    app: &Router,
    jobs: &Jobs,
    address: &str,
    headers: &[(&str, &str)],
) -> (Vec<u8>, Duration) {
    let mut viewers = Vec::new();
    for _ in 0..VIEWERS {
        let response = ask(app, "GET", address, headers).await;
        viewers.push(response.into_body().into_data_stream());
    }
    let (mut sent, mut fastest) = (Vec::new(), Duration::MAX);
    for change in 0..=CHANGES {
        tokio::time::advance(Duration::from_millis(300)).await;
        jobs.tick().await;
        let start = Instant::now();
        for viewer in &mut viewers {
            sent = next(viewer).await;
        }
        // The first is the streams starting.
        if change > 0 {
            fastest = fastest.min(start.elapsed() / VIEWERS);
        }
    }
    (sent, fastest)
}

fn gzipped(bytes: &[u8]) -> usize {
    let mut gzip = Command::new("gzip")
        .arg("-c")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("gzip is installed");
    let mut stdin = gzip.stdin.take().expect("it was piped");
    stdin.write_all(bytes).expect("gzip reads");
    drop(stdin);
    gzip.wait_with_output().expect("gzip ends").stdout.len()
}

fn row(what: &str, bytes: &[u8], each: Option<Duration>) {
    let each = each.map_or_else(String::new, |each| {
        format!("{:.1} µs", each.as_secs_f64() * 1e6)
    });
    println!(
        "{what:<44}{:>9}{:>9}{each:>12}",
        bytes.len(),
        gzipped(bytes)
    );
}

#[tokio::main(flavor = "current_thread", start_paused = true)]
async fn main() {
    println!("{:<44}{:>9}{:>9}{:>12}", "", "bytes", "gzipped", "server");

    let jobs = queue().await;
    let app = plain(jobs.clone());
    row(
        "load, by hand",
        &body(ask(&app, "GET", "/", &[]).await).await,
        Some(loads(&app).await),
    );
    let ours = downloads::app(queue().await);
    let page = body(ask(&ours, "GET", "/", &[]).await).await;
    row("load, askamastar", &page, Some(loads(&ours).await));

    println!();
    let (sent, each) = updates(&app, &jobs, "/main", &[]).await;
    row("update, by hand, <main>", &sent, Some(each));
    let jobs = queue().await;
    let (sent, each) = updates(&plain(jobs.clone()), &jobs, "/section", &[]).await;
    row("update, by hand, the one section", &sent, Some(each));
    let jobs = queue().await;
    let ours = downloads::app(jobs.clone());
    let page = body(ask(&ours, "GET", "/", &[]).await).await;
    let page = String::from_utf8(page).expect("text");
    let seen = page.split("data-seen=\"").nth(1).expect("a version");
    let seen = seen.split('"').next().expect("a version");
    let headers = [("datastar-request", "true"), ("last-event-id", seen)];
    let (sent, each) = updates(&ours, &jobs, "/", &headers).await;
    row("update, askamastar", &sent, Some(each));

    println!();
    let jobs = queue().await;
    let app = plain(jobs);
    let answer = ask(&app, "POST", "/downloads/8/cancel", &[]).await;
    row("action, by hand, 1 request", &body(answer).await, None);
    let ours = downloads::app(queue().await);
    let in_place = [("datastar-request", "true")];
    let answer = ask(&ours, "POST", "/downloads/8/cancel", &in_place).await;
    let mut both = body(answer).await;
    both.extend(body(ask(&ours, "GET", "/", &in_place).await).await);
    row("action, askamastar, 2 requests", &both, None);
}
