//! The board example, end to end: what somebody dragging a card, somebody pressing its buttons and somebody else watching
//! are each sent.

#[path = "../examples/board/main.rs"]
#[expect(dead_code, reason = "the example's own `main`, and what it starts")]
mod board;

mod client;

use axum::Router;
use axum::http::StatusCode;
use axum::response::Response;
use board::Shop;
use client::{Following, IN_PLACE, ask, text, version};

/// The sample's first few: 1, 3 and 5 are booked in, 2 and 6 on the stand, and 4 is ready.
async fn workshop() -> (Shop, Router) {
    let shop = Shop::sample(6).await;
    (shop.clone(), board::app(shop))
}

async fn page(app: &Router, address: &str) -> String {
    text(ask(app, address, &[]).await).await
}

async fn send(app: &Router, action: &str, form: &str, from: &str) -> Response {
    let from = format!("http://localhost{from}");
    let headers = [("sec-fetch-site", "same-origin"), ("referer", &*from)];
    client::send(app, action, form, &headers).await
}

/// What is in each column, in order.
fn columns(page: &str) -> String {
    let ids = |column: &str| {
        let cards = column.split("<li id=\"repair-").skip(1);
        let ids: Vec<_> = cards.map(|card| card.split('"').next().unwrap()).collect();
        ids.join(" ")
    };
    let columns: Vec<_> = page.split("<ul ").skip(1).map(ids).collect();
    columns.join(" | ")
}

/// The page's own text of the card.
fn card(page: &str, id: u32) -> &str {
    let (_, card) = page.split_once(&format!("<li id=\"repair-{id}\"")).unwrap();
    card.split_once("</li>").unwrap().0
}

/// What the button of a card called `label` sends.
fn button(page: &str, id: u32, label: &str) -> String {
    let mut buttons = card(page, id).split("<button name=\"to\" value=\"").skip(1);
    let button = buttons.find(|button| button.split('>').next().unwrap().ends_with(label));
    button.unwrap().split('"').next().unwrap().to_owned()
}

#[tokio::test]
async fn a_card_goes_where_it_is_put_and_whoever_put_it_stays() {
    let (_, app) = workshop().await;
    assert_eq!(columns(&page(&app, "/").await), "1 3 5 | 2 6 | 4");
    for (id, to, after) in [
        (5, "booked-1", "5 1 3 | 2 6 | 4"),
        (5, "booked", "1 3 5 | 2 6 | 4"),
        (3, "stand-6", "1 5 | 2 3 6 | 4"),
        (1, "ready", "5 | 2 3 6 | 4 1"),
        (5, "ready-4", " | 2 3 6 | 5 4 1"),
    ] {
        let answer = send(
            &app,
            &format!("/repairs/{id}/move"),
            &format!("to={to}"),
            "/?q=e",
        )
        .await;
        assert_eq!(answer.status(), StatusCode::SEE_OTHER);
        assert_eq!(answer.headers()["location"], "/?q=e");
        assert_eq!(columns(&page(&app, "/").await), after, "{id} to {to}");
    }
}

#[tokio::test]
async fn the_buttons_of_a_card_say_the_places_a_drag_would() {
    let (_, app) = workshop().await;
    let drawn = page(&app, "/").await;
    for (id, label, place) in [
        (3, "up\"", "booked-1"),
        (3, "down\"", "booked"),
        (1, "down\"", "booked-5"),
        (3, "right\"", "stand"),
        (4, "left\"", "stand"),
        // Nowhere to go, so where it is.
        (1, "up\"", "booked-1"),
        (5, "down\"", "booked-5"),
        (3, "left\"", "booked-3"),
    ] {
        assert_eq!(button(&drawn, id, label), place, "{id} {label}");
        assert!(drawn.contains(&format!("data-place=\"{place}\"")));
    }
}

#[tokio::test]
async fn a_button_goes_past_what_a_search_leaves_out() {
    let (_, app) = workshop().await;
    // A Brompton, brakes and a bracket. 3 is between the first two.
    let found = page(&app, "/?q=br").await;
    assert_eq!(columns(&found), "1 5 | 2 | ");
    let up = button(&found, 5, "up\"");
    send(&app, "/repairs/5/move", &format!("to={up}"), "/?q=br").await;
    assert_eq!(columns(&page(&app, "/?q=br").await), "5 1 | 2 | ");
    assert_eq!(columns(&page(&app, "/").await), "5 1 3 | 2 6 | 4");
}

#[tokio::test]
async fn a_card_that_is_gone_is_not_moved() {
    let (shop, app) = workshop().await;
    let drawn = page(&app, "/").await;
    let mut following = Following::of(&app, "/", version(&drawn)).await;
    shop.remove(3).await;
    let sent = following.next().await.unwrap();
    assert!(sent.contains("[id=\"repair-3\"]"), "{sent}");

    let answer = send(&app, "/repairs/3/move", "to=stand", "/").await;
    assert_eq!(answer.status(), StatusCode::SEE_OTHER);
    assert_eq!(columns(&page(&app, "/").await), "1 5 | 2 6 | 4");
}

#[tokio::test]
async fn a_place_before_a_card_that_has_left_the_column_is_the_end_of_it() {
    let (shop, app) = workshop().await;
    send(&app, "/repairs/2/move", "to=ready", "/").await;
    send(&app, "/repairs/1/move", "to=stand-2", "/").await;
    assert_eq!(columns(&page(&app, "/").await), "3 5 | 6 1 | 4 2");
    shop.remove(6).await;
    send(&app, "/repairs/5/move", "to=stand-6", "/").await;
    assert_eq!(columns(&page(&app, "/").await), "3 | 1 5 | 4 2");
}

#[tokio::test]
async fn of_two_people_moving_a_card_the_last_has_it_and_both_see_that() {
    let (_, app) = workshop().await;
    let drawn = page(&app, "/").await;
    let mut first = Following::of(&app, "/", version(&drawn)).await;
    let mut second = Following::of(&app, "/", version(&drawn)).await;
    send(&app, "/repairs/1/move", "to=ready", "/").await;
    send(&app, "/repairs/1/move", "to=stand-2", "/").await;
    let now = page(&app, "/").await;
    assert_eq!(columns(&now), "3 5 | 1 2 6 | 4");
    for following in [&mut first, &mut second] {
        let sent = following.next().await.unwrap();
        assert!(sent.contains("data-place=\"stand-1\""), "{sent}");
        assert!(sent.contains(&format!("id: {}\n", version(&now))), "{sent}");
    }
}

/// The window that dropped it shows it there already, and has to be told that it is not.
#[tokio::test]
async fn a_move_that_changes_nothing_still_draws_the_card_again() {
    let (_, app) = workshop().await;
    let drawn = page(&app, "/").await;
    let mut following = Following::of(&app, "/", version(&drawn)).await;
    send(&app, "/repairs/1/move", "to=stand", "/").await;
    send(&app, "/repairs/1/move", "to=booked-3", "/").await;
    let sent = following.next().await.unwrap();
    assert!(sent.contains("<li id=\"repair-1\""), "{sent}");
    for other in ["repair-2", "repair-3", "id=\"stand\""] {
        assert!(!sent.contains(&format!("<li id=\"{other}\"")), "{sent}");
    }
}

#[tokio::test]
async fn a_place_that_is_not_one_is_refused() {
    let (_, app) = workshop().await;
    for to in ["", "to=", "to=shed", "to=stand-x", "to=stand-2-3"] {
        let answer = send(&app, "/repairs/1/move", to, "/").await;
        assert_eq!(answer.status(), StatusCode::UNPROCESSABLE_ENTITY, "{to}");
    }
}

/// Datastar runs its attributes as script, so the ones a drag needs are the same whatever is on the board.
#[tokio::test]
async fn nothing_on_the_board_reaches_an_expression() {
    let (shop, app) = workshop().await;
    let drag = |page: &str| {
        let (_, main) = page.split_once("<main ").unwrap();
        main.split_once("<section>").unwrap().0.to_owned()
    };
    let before = drag(&page(&app, "/").await);
    assert!(before.contains("data-on:drop="));
    let hostile = r#"');alert(1)//"><b>"#;
    shop.add(hostile, hostile).await;
    let address = "/?q=%27%29%3Balert%281%29%2F%2F%22%3E%3Cb%3E";
    let after = text(ask(&app, address, &[IN_PLACE]).await).await;
    assert_eq!(columns(&after), "7 |  | ");
    assert_eq!(drag(&after), before);
    assert!(!card(&after, 7).contains("<b>\"") && !after.contains("//\"><b>"));
}
