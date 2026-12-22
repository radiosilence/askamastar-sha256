//! What a change to one row of ten thousand costs, beside the same page wired to Datastar by hand.
//!
//! `cargo bench --bench rows`. By hand it is drawn two ways: the whole list again, and the one row, by code that has
//! been told which it is. Everything is asked in process on one thread, as in `plain.rs`.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use askama::Template;
use askama_datastar::{Html, Pace, PatchElements, paced, stream};
use askamastar::{Address as _, Changes, Page, RouterExt, get, post, view, watch};
use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::Request;
use axum::response::Response;
use axum::routing::get as at;
use futures_util::StreamExt as _;
use tokio::sync::watch::Sender;
use tower::ServiceExt as _;

const ROWS: u32 = 10_000;
const CHANGES: u32 = 40;

#[derive(Clone)]
struct Item {
    id: u32,
    label: String,
    count: u32,
}

#[derive(Clone)]
struct App {
    rows: Arc<Mutex<Vec<Item>>>,
    changed: Sender<()>,
}

impl App {
    fn new() -> Self {
        let row = |id| Item {
            id,
            label: format!("Row number {id}"),
            count: 0,
        };
        Self {
            rows: Arc::new(Mutex::new((1..=ROWS).map(row).collect())),
            changed: Sender::new(()),
        }
    }

    fn edit(&self, edit: impl FnOnce(&mut Vec<Item>)) {
        edit(&mut self.rows.lock().expect("nobody panicked"));
        self.changed.send_replace(());
    }

    fn all(&self) -> Vec<Item> {
        self.rows.lock().expect("nobody panicked").clone()
    }
}

#[get("/")]
struct Rows;

#[get("/rows/{id}")]
struct Row {
    id: u32,
}

/// Only written, not answered.
#[expect(dead_code)]
#[post("/rows/{id}/remove")]
struct Remove {
    id: u32,
}

#[view("bench/rows.html")]
struct RowsView {
    rows: Vec<Item>,
}

impl Page for Rows {
    type Cx = State<App>;
    type View = RowsView;

    async fn load(&self, app: &State<App>) -> axum::response::Result<RowsView> {
        std::future::ready(Ok(RowsView { rows: app.all() })).await
    }

    fn changes(&self, app: &State<App>) -> Option<Changes> {
        Some(watch(app.changed.subscribe()))
    }
}

/// The same rows, with their addresses written out.
#[derive(Template)]
#[template(path = "bench/rows-plain.html", blocks = ["rows"])]
struct Plain {
    rows: Vec<Item>,
}

fn follow(app: &App, draw: fn(&App) -> PatchElements) -> Response {
    let (app, changed) = (app.clone(), app.changed.subscribe());
    stream(paced(watch(changed), Pace::default()).map(move |()| draw(&app)))
}

fn list(app: &App) -> PatchElements {
    let html = Plain { rows: app.all() }.as_rows().render();
    Html::trusted(html.expect("it draws")).patch()
}

/// Knowing that it is the middle one that changes.
fn middle(app: &App) -> PatchElements {
    let rows = app.rows.lock().expect("nobody panicked");
    let rows = vec![rows[rows.len() / 2].clone()];
    let html = Plain { rows }.as_rows().render().expect("it draws");
    let row = html.find("<li").expect("a row")..html.rfind("</ul>").expect("its end");
    Html::trusted(html[row].trim_end()).patch()
}

async fn ask(app: &Router, address: &str, headers: &[(&str, &str)]) -> Response {
    let mut request = Request::builder().uri(address);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request.body(Body::empty()).expect("a request");
    app.clone().oneshot(request).await.expect("an answer")
}

/// What an open page is sent for each `change`, and the time of the fastest.
async fn measure(
    what: &str,
    app: &App,
    router: &Router,
    address: &str,
    headers: &[(&str, &str)],
    change: impl Fn(&mut Vec<Item>),
) {
    let mut viewer = ask(router, address, headers)
        .await
        .into_body()
        .into_data_stream();
    let (mut bytes, mut fastest) = (0, Duration::MAX);
    for turn in 0..=CHANGES {
        tokio::time::advance(Duration::from_millis(300)).await;
        app.edit(&change);
        let start = Instant::now();
        let sent = loop {
            let sent = viewer.next().await.expect("it is open").expect("bytes");
            if !sent.starts_with(b":") {
                break sent;
            }
        };
        // The first is the page, for one that has no version.
        if turn > 0 {
            fastest = fastest.min(start.elapsed());
            bytes = sent.len();
        }
    }
    let ms = fastest.as_secs_f64() * 1e3;
    println!("{what:<34}{bytes:>10}{ms:>11.2} ms");
}

#[tokio::main(flavor = "current_thread", start_paused = true)]
async fn main() {
    println!("{:<34}{:>10}{:>14}", "", "bytes", "server");
    let app = App::new();
    let plain = Router::new()
        .route(
            "/list",
            at(|State(app): State<App>| async move { follow(&app, list) }),
        )
        .route(
            "/row",
            at(|State(app): State<App>| async move { follow(&app, middle) }),
        )
        .with_state(app.clone());
    let ours = Router::new().page::<Rows>().with_state(app.clone());
    let live = [("datastar-request", "true"), ("last-event-id", "")];

    let count = |rows: &mut Vec<Item>| {
        let middle = rows.len() / 2;
        rows[middle].count += 1;
    };
    measure(
        "one row, by hand, the list",
        &app,
        &plain,
        "/list",
        &[],
        count,
    )
    .await;
    measure(
        "one row, by hand, the row",
        &app,
        &plain,
        "/row",
        &[],
        count,
    )
    .await;
    measure("one row, askamastar", &app, &ours, "/", &live, count).await;
    let add = |rows: &mut Vec<Item>| {
        let id = u32::try_from(rows.len()).expect("few") + 1;
        let label = format!("Row number {id}");
        rows.insert(
            0,
            Item {
                id,
                label,
                count: 0,
            },
        );
    };
    measure(
        "a new row, by hand, the list",
        &app,
        &plain,
        "/list",
        &[],
        add,
    )
    .await;
    measure("a new row, askamastar", &app, &ours, "/", &live, add).await;

    let view = RowsView { rows: app.all() };
    let mut fastest = [Duration::MAX; 2];
    for _ in 0..CHANGES {
        let start = Instant::now();
        std::hint::black_box(app.all());
        fastest[0] = fastest[0].min(start.elapsed());
        let start = Instant::now();
        std::hint::black_box(view.render().expect("it draws"));
        fastest[1] = fastest[1].min(start.elapsed());
    }
    let [load, draw] = fastest.map(|time| time.as_secs_f64() * 1e3);
    println!("\nof which loading the rows is {load:.2} ms, and drawing them {draw:.2} ms");
}
