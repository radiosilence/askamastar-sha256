//! A board for a bicycle workshop: repairs in three columns, dragged into order and from one to the next. Every window
//! open on it shows the same order, and all of it works from the keyboard and with scripts turned off.
//!
//! `cargo run --example board`, then open <http://127.0.0.1:3000>. `cargo run --example board -- 1000` has that many
//! repairs, and `PORT` is another port.
//!
//! A drag and a button on a card send one form, [`Move`]: where the card goes, as the page was drawn. `drag.html` has
//! what a drag needs of the browser, and `shop.rs` is the workshop, which knows nothing of the web.

pub(crate) mod shop;

use askamastar::{Address, Back, Changes, Page, RouterExt, get, post, view, watch};
use axum::Router;
use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::response::{Redirect, Result};

pub(crate) use shop::Shop;
use shop::{Place, Repair, Stage};

/// Every repair, or those a search finds.
#[get("/")]
struct Board {
    q: String,
}

#[post("/repairs")]
struct Add {
    bike: String,
    work: String,
}

/// Puts a repair somewhere. A button has one name and one value, so a [`Place`] is one field.
#[post("/repairs/{id}/move")]
struct Move {
    id: u32,
    to: Place,
}

#[post("/repairs/{id}/remove")]
struct Remove {
    id: u32,
}

#[view("board/board.html")]
struct BoardView {
    at: Board,
    columns: Vec<Column>,
}

struct Column {
    stage: Stage,
    cards: Vec<Card>,
}

/// A repair, and where each of its buttons puts it. A button with nowhere to go puts it where it is.
struct Card {
    repair: Repair,
    place: Place,
    up: Place,
    down: Place,
    left: Place,
    right: Place,
}

impl Card {
    fn buttons(&self) -> [(Place, &'static str, &'static str); 4] {
        [
            (self.up, "up", "↑"),
            (self.down, "down", "↓"),
            (self.left, "left", "←"),
            (self.right, "right", "→"),
        ]
    }
}

impl Column {
    /// The places are among the repairs that are shown: with a search, up is above the next one that it found.
    fn new(stage: Stage, repairs: &[Repair]) -> Self {
        let before = |repair: Option<&Repair>| Place {
            stage,
            before: repair.map(|repair| repair.id),
        };
        let beside = |stage: Option<Stage>, place| {
            stage.map_or(place, |stage| Place {
                stage,
                before: None,
            })
        };
        let cards = repairs.iter().enumerate().map(|(i, repair)| {
            let place = before(Some(repair));
            Card {
                repair: repair.clone(),
                place,
                up: before(repairs.get(i.saturating_sub(1))),
                down: if i + 1 == repairs.len() {
                    place
                } else {
                    before(repairs.get(i + 2))
                },
                left: beside(stage.before(), place),
                right: beside(stage.after(), place),
            }
        });
        Self {
            stage,
            cards: cards.collect(),
        }
    }

    fn end(&self) -> Place {
        Place {
            stage: self.stage,
            before: None,
        }
    }
}

impl Page for Board {
    type Cx = State<Shop>;
    type View = BoardView;

    async fn load(&self, shop: &State<Shop>) -> Result<BoardView> {
        let mut found = shop.matching(self.q.trim()).await;
        let columns = Stage::ALL.map(|stage| {
            let here = found.extract_if(.., |repair| repair.stage == stage);
            Column::new(stage, &here.collect::<Vec<_>>())
        });
        Ok(BoardView {
            at: self.clone(),
            columns: columns.into(),
        })
    }

    fn changes(&self, shop: &State<Shop>) -> Option<Changes> {
        Some(watch(shop.changes()))
    }
}

async fn add(State(shop): State<Shop>, Add { bike, work }: Add) -> Redirect {
    if !bike.trim().is_empty() {
        shop.add(bike.trim(), work.trim()).await;
    }
    Board::at().redirect()
}

/// One that is gone is not moved, and whoever asked sees that it is gone.
async fn put(State(shop): State<Shop>, back: Back, Move { id, to }: Move) -> Redirect {
    shop.put(id, to).await;
    back.or(&Board::at())
}

async fn remove(State(shop): State<Shop>, back: Back, Remove { id }: Remove) -> Redirect {
    shop.remove(id).await;
    back.or(&Board::at())
}

pub(crate) fn app(shop: Shop) -> Router {
    let style = ([(CONTENT_TYPE, "text/css")], include_str!("style.css"));
    Router::new()
        .page::<Board>()
        .handle(add)
        .handle(put)
        .handle(remove)
        .datastar()
        .route("/style.css", axum::routing::get(style))
        .with_state(shop)
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let repairs = std::env::args().nth(1).and_then(|n| n.parse().ok());
    let port = std::env::var("PORT")
        .ok()
        .and_then(|port| port.parse().ok());
    let shop = Shop::sample(repairs.unwrap_or(10)).await;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port.unwrap_or(3000))).await?;
    axum::serve(listener, app(shop)).await
}
