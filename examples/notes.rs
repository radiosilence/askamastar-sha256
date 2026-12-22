//! A notes board, the whole of it in one file. What a page shows is its address, a note added in one window appears in
//! every other, and all of it works with scripts turned off.
//!
//! `cargo run --example notes`, then open <http://127.0.0.1:3000>.

use std::sync::Arc;

use askamastar::{Address, Changes, Page, RouterExt, get, post, view, watch};
use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Result};
use serde::{Deserialize, Serialize};
use tokio::sync::{RwLock, watch as channel};

// Where everything is.

/// Every note, or those a search finds.
#[get("/")]
struct Board {
    q: String,
    sort: Sort,
    #[default(1)]
    page: usize,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Sort {
    #[default]
    Newest,
    Oldest,
}

#[get("/notes/{id}")]
struct Note {
    id: usize,
}

#[post("/notes")]
struct Add {
    text: String,
}

#[post("/notes/{id}/delete")]
struct Delete {
    id: usize,
}

// What the pages show.

/// What every page has around it.
struct Layout {
    count: usize,
}

const PAGE: usize = 5;

#[view("notes/board.html")]
struct BoardView {
    layout: Layout,
    at: Board,
    notes: Vec<(usize, String)>,
    more: bool,
}

impl Page for Board {
    type Cx = State<Notes>;
    type View = BoardView;

    async fn load(&self, notes: &State<Notes>) -> Result<BoardView> {
        let mut found = notes.matching(&self.q).await;
        if self.sort == Sort::Newest {
            found.reverse();
        }
        let before = self.page.saturating_sub(1).saturating_mul(PAGE);
        Ok(BoardView {
            layout: notes.layout().await,
            at: self.clone(),
            more: found.len() > before.saturating_add(PAGE),
            notes: found.into_iter().skip(before).take(PAGE).collect(),
        })
    }

    fn changes(&self, notes: &State<Notes>) -> Option<Changes> {
        Some(watch(notes.changed.subscribe()))
    }
}

#[view("notes/note.html")]
struct NoteView {
    layout: Layout,
    id: usize,
    text: String,
}

impl Page for Note {
    type Cx = State<Notes>;
    type View = NoteView;

    async fn load(&self, notes: &State<Notes>) -> Result<NoteView> {
        Ok(NoteView {
            layout: notes.layout().await,
            id: self.id,
            text: notes.get(self.id).await.ok_or(StatusCode::NOT_FOUND)?,
        })
    }

    fn changes(&self, notes: &State<Notes>) -> Option<Changes> {
        Some(watch(notes.changed.subscribe()))
    }
}

// What can be done to them.

async fn add(State(notes): State<Notes>, Add { text }: Add) -> impl IntoResponse {
    if !text.trim().is_empty() {
        notes.add(text.trim()).await;
    }
    Board::at().redirect()
}

async fn delete(Delete { id }: Delete, State(notes): State<Notes>) -> Redirect {
    notes.delete(id).await;
    Board::at().redirect()
}

pub(crate) fn app(notes: Notes) -> Router {
    Router::new()
        .page::<Board>()
        .page::<Note>()
        .handle(add)
        .handle(delete)
        .datastar()
        .with_state(notes)
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    axum::serve(listener, app(Notes::default())).await
}

/// The notes by id, a deleted one leaving its id behind, and word of every change to them.
#[derive(Clone, Default)]
pub(crate) struct Notes {
    all: Arc<RwLock<Vec<Option<String>>>>,
    changed: channel::Sender<()>,
}

impl Notes {
    pub(crate) async fn add(&self, text: &str) {
        self.all.write().await.push(Some(text.to_owned()));
        self.changed.send_replace(());
    }

    pub(crate) async fn delete(&self, id: usize) {
        if let Some(note) = self.all.write().await.get_mut(id) {
            *note = None;
        }
        self.changed.send_replace(());
    }

    async fn get(&self, id: usize) -> Option<String> {
        self.all.read().await.get(id).cloned().flatten()
    }

    async fn matching(&self, q: &str) -> Vec<(usize, String)> {
        let all = self.all.read().await;
        let notes = all.iter().enumerate();
        notes
            .filter_map(|(id, note)| Some((id, note.clone()?)))
            .filter(|(_, note)| note.contains(q))
            .collect()
    }

    async fn layout(&self) -> Layout {
        Layout {
            count: self.matching("").await.len(),
        }
    }
}
