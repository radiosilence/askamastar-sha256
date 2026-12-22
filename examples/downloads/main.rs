//! A queue of downloads, two at a time, which asks when a link has several formats. The files are pretend; the queue is
//! not: its progress shows in every window open on it, and all of it works with scripts turned off.
//!
//! `cargo run --example downloads`, then open <http://127.0.0.1:3000>.
//!
//! This file is where everything is and what can be done. `list.rs` and `download.rs` are the two pages, and `jobs.rs`
//! is the queue, which knows nothing of the web.

mod download;
pub(crate) mod jobs;
mod list;

use askamastar::{Address, Back, RouterExt, get, post};
use axum::Router;
use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::response::Redirect;
use serde::{Deserialize, Serialize};

pub(crate) use jobs::Jobs;
use jobs::{Format, Overall};

/// Every download, by what it needs.
#[get("/")]
struct Downloads {
    /// Narrows the finished ones.
    q: String,
    #[default(1)]
    page: usize,
    /// A link that was not added, for the page to say why.
    refused: String,
}

/// One download, its files and what has happened to it.
#[get("/downloads/{id}")]
struct Download {
    id: u32,
}

#[post("/downloads")]
struct Add {
    link: String,
}

/// An answer to which format it should be.
#[post("/downloads/{id}/format")]
struct Choose {
    id: u32,
    format: Format,
}

#[post("/downloads/{id}/{what}")]
struct Act {
    id: u32,
    what: What,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum What {
    Cancel,
    Retry,
}

#[post("/downloads/{id}/remove")]
struct Remove {
    id: u32,
}

/// What every page has around it.
struct Layout {
    overall: Overall,
}

impl Layout {
    async fn of(jobs: &Jobs) -> Self {
        Self {
            overall: jobs.overall().await,
        }
    }
}

/// A link that cannot be added goes back in the address, so the page that explains it can be reloaded like any other.
async fn add(State(jobs): State<Jobs>, Add { link }: Add) -> Redirect {
    match jobs.add(&link).await {
        Ok(_) => Downloads::at().redirect(),
        Err(_) => Downloads::at().refused(link).redirect(),
    }
}

async fn choose(State(jobs): State<Jobs>, back: Back, Choose { id, format }: Choose) -> Redirect {
    jobs.choose(id, format).await;
    back.or(&Downloads::at())
}

async fn act(State(jobs): State<Jobs>, back: Back, Act { id, what }: Act) -> Redirect {
    match what {
        What::Cancel => jobs.cancel(id).await,
        What::Retry => jobs.retry(id).await,
    }
    back.or(&Downloads::at())
}

/// Asked for on the download's own page, which is then gone.
async fn remove(State(jobs): State<Jobs>, Remove { id }: Remove) -> Redirect {
    jobs.remove(id).await;
    Downloads::at().redirect()
}

pub(crate) fn app(jobs: Jobs) -> Router {
    let style = ([(CONTENT_TYPE, "text/css")], include_str!("style.css"));
    Router::new()
        .page::<Downloads>()
        .page::<Download>()
        .handle(add)
        .handle(choose)
        .handle(act)
        .handle(remove)
        .datastar()
        .route("/style.css", axum::routing::get(style))
        .with_state(jobs)
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let jobs = Jobs::sample().await;
    tokio::spawn(jobs.clone().run());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    axum::serve(listener, app(jobs)).await
}
