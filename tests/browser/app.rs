//! An application with something on it for each thing a browser could get wrong.

#![expect(
    clippy::unused_async_trait_impl,
    reason = "most of these pages have nothing to wait for"
)]

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use askama_datastar::{Html, events};
use askamastar::{Address, Changes, Page, RouterExt, get, post, view, watch};
use axum::Router;
use axum::extract::{FromRequestParts, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Redirect, Response, Result};
use axum::routing::get;
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio::sync::watch::Sender;
use tokio::time::sleep;

#[get("/")]
pub struct Home {
    q: String,
}

#[get("/plain")]
pub struct Plain {}

#[get("/third")]
pub struct Third {}

/// A page that takes half a second to load.
#[get("/slow")]
pub struct Slow {}

/// Does `name` after `ms`, and leads to `to`, or fails.
#[post("/do")]
pub struct Do {
    name: String,
    #[default(0)]
    ms: u64,
    to: String,
}

/// Answered by a login in place of what was asked for, as every page is from then on.
#[post("/gate")]
pub struct Gate {}

#[derive(Clone)]
pub struct App {
    done: Arc<Mutex<Vec<String>>>,
    changed: Sender<()>,
    is_locked: Arc<Mutex<bool>>,
    drawn: Arc<AtomicU32>,
    /// Another site.
    away: Arc<str>,
}

impl App {
    /// Does something, as somebody else would.
    pub fn act(&self, name: &str) {
        self.done.lock().unwrap().push(name.to_owned());
        self.changed.send_replace(());
    }

    pub fn done(&self) -> Vec<String> {
        self.done.lock().unwrap().clone()
    }
}

/// A form that posts [`Do`].
struct Button {
    id: &'static str,
    ms: u64,
    to: String,
}

#[view("browser/page.html")]
pub struct Screen {
    heading: &'static str,
    home: Home,
    buttons: Vec<Button>,
    done: Vec<String>,
    items: Vec<u32>,
    /// Different each time it is drawn.
    drawn: u32,
}

impl Screen {
    fn of(app: &App, heading: &'static str, home: Home) -> Self {
        let button = |id, ms, to: &str| Button {
            id,
            ms,
            to: to.to_owned(),
        };
        let items = (0..60).filter(|i| format!("item {i}.").contains(&home.q));
        Self {
            heading,
            buttons: vec![
                button("here", 400, "/"),
                button("here-too", 400, "/"),
                button("plain", 600, "/plain"),
                button("third", 200, "/third"),
                button("fails", 0, "fail"),
                button("away", 0, &app.away),
            ],
            items: items.collect(),
            home,
            done: app.done(),
            drawn: app.drawn.fetch_add(1, Ordering::Relaxed),
        }
    }
}

/// The application, to somebody the login has not stopped.
pub struct Entered(App);

impl FromRequestParts<App> for Entered {
    type Rejection = Redirect;

    async fn from_request_parts(_: &mut Parts, app: &App) -> Result<Self, Redirect> {
        if *app.is_locked.lock().unwrap() {
            return Err(Redirect::to("/login"));
        }
        Ok(Self(app.clone()))
    }
}

impl Page for Home {
    type Cx = Entered;
    type View = Screen;

    async fn load(&self, Entered(app): &Entered) -> Result<Screen> {
        Ok(Screen::of(app, "Home", self.clone()))
    }

    fn changes(&self, Entered(app): &Entered) -> Option<Changes> {
        Some(watch(app.changed.subscribe()))
    }
}

impl Page for Plain {
    type Cx = Entered;
    type View = Screen;

    async fn load(&self, Entered(app): &Entered) -> Result<Screen> {
        Ok(Screen::of(app, "Plain", Home::at()))
    }
}

impl Page for Third {
    type Cx = Entered;
    type View = Screen;

    async fn load(&self, Entered(app): &Entered) -> Result<Screen> {
        Ok(Screen::of(app, "Third", Home::at()))
    }
}

impl Page for Slow {
    type Cx = Entered;
    type View = Screen;

    async fn load(&self, Entered(app): &Entered) -> Result<Screen> {
        sleep(Duration::from_millis(500)).await;
        Ok(Screen::of(app, "Slow", Home::at()))
    }
}

async fn act(State(app): State<App>, Do { name, ms, to }: Do) -> Result<Redirect> {
    sleep(Duration::from_millis(ms)).await;
    if to == "fail" {
        return Err(StatusCode::INTERNAL_SERVER_ERROR.into());
    }
    app.act(&name);
    Ok(Redirect::to(&to))
}

const LOGIN: &str = "<!doctype html><html><body><p>Log in</p></body></html>";

async fn gate(State(app): State<App>, Gate {}: Gate) -> Response {
    *app.is_locked.lock().unwrap() = true;
    axum::response::Html(LOGIN).into_response()
}

fn router(app: App) -> Router {
    let away = app.away.to_string();
    Router::new()
        .page::<Home>()
        .page::<Plain>()
        .page::<Third>()
        .page::<Slow>()
        .handle(act)
        .handle(gate)
        .datastar()
        .route("/login", get(async || axum::response::Html(LOGIN)))
        .route("/file", get(async || "a file"))
        .route("/away", get(async move || Redirect::to(&away)))
        .route(
            "/into",
            get(async || {
                let read = Html::trusted("<p id=\"said\">read since</p>");
                events([read.patch().into()])
            }),
        )
        .with_state(app)
}

/// The application on a port, which can be stopped and started there again.
pub struct Server {
    pub app: App,
    at: SocketAddr,
    running: Option<Runtime>,
    away: Option<Runtime>,
}

/// Runs `router` by itself, so that stopping it drops every connection it has.
fn serve(at: SocketAddr, router: impl FnOnce(SocketAddr) -> Router) -> (SocketAddr, Runtime) {
    let runtime = Runtime::new().unwrap();
    let listener = std::thread::scope(|scope| {
        let bound = scope.spawn(|| runtime.block_on(TcpListener::bind(at)));
        bound.join().unwrap().unwrap()
    });
    let at = listener.local_addr().unwrap();
    let router = router(at);
    runtime.spawn(async move { axum::serve(listener, router).await.unwrap() });
    (at, runtime)
}

impl Server {
    pub fn start() -> Self {
        let any = SocketAddr::from(([127, 0, 0, 1], 0));
        let page = get(async || axum::response::Html("<title>Away</title><p>Another site</p>"));
        let (away, elsewhere) = serve(any, |_| Router::new().route("/", page));
        let app = App {
            done: Arc::default(),
            changed: Sender::new(()),
            is_locked: Arc::default(),
            drawn: Arc::default(),
            away: format!("http://{away}/").into(),
        };
        let (at, running) = serve(any, |_| router(app.clone()));
        Self {
            app,
            at,
            running: Some(running),
            away: Some(elsewhere),
        }
    }

    pub fn address(&self, path: &str) -> String {
        format!("http://{}{path}", self.at)
    }

    pub fn stop(&mut self) {
        if let Some(running) = self.running.take() {
            running.shutdown_background();
        }
    }

    pub fn start_again(&mut self) {
        let app = self.app.clone();
        self.running = Some(serve(self.at, |_| router(app)).1);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // A runtime waits for its tasks if it is only dropped, which a test that is one itself may not do.
        self.stop();
        if let Some(away) = self.away.take() {
            away.shutdown_background();
        }
    }
}
