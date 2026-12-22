//! Addresses and forms, written and read back through axum's router.

use askamastar::{Back, DrawError, Page, RouterExt, View, get, post};
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Redirect};
use serde::{Deserialize, Serialize};
use tower::ServiceExt as _;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Tab {
    #[default]
    Tracks,
    Notes,
}

#[get("/artists/{artist}/albums/{id}")]
#[derive(Debug, PartialEq)]
struct Album {
    // In another order than the path's, which is the one `at` goes by.
    id: u32,
    tab: Tab,
    #[default(1)]
    page: u32,
    tags: Vec<String>,
    near: Option<u32>,
    artist: String,
}

async fn album(album: Album) -> String {
    format!("{album:?}")
}

#[post("/albums/{id}/{tab}")]
struct Rename {
    id: u32,
    tab: Tab,
    title: String,
    #[default(false)]
    quiet: bool,
}

async fn rename(
    Rename {
        id,
        tab,
        title,
        quiet,
    }: Rename,
) -> String {
    format!("{id} {tab:?} {title} {quiet}")
}

async fn answer(request: Request<Body>) -> (StatusCode, String) {
    let app: Router = Router::new().handle(album).handle(rename);
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

async fn at(address: &str) -> (StatusCode, String) {
    answer(Request::get(address).body(Body::empty()).unwrap()).await
}

async fn send(address: &str, form: &'static str) -> (StatusCode, String) {
    let request =
        Request::post(address).header("content-type", "application/x-www-form-urlencoded");
    answer(request.body(form.into()).unwrap()).await
}

#[tokio::test]
async fn an_address_is_read_back_as_it_was_written() {
    let hostile = r#"a/b?c=d&e#f"g'h <i> %2F +é"#;
    let album = Album::at(hostile, 7)
        .tab(Tab::Notes)
        .page(3)
        .tags(vec![hostile.to_owned(), String::new()])
        .near(Some(&9));
    let address = album.to_string();
    assert!(
        address
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b"\"'<>#".contains(&b)),
        "nothing in it needs escaping but `&`: {address}"
    );
    assert_eq!(at(&address).await, (StatusCode::OK, format!("{album:?}")));
}

#[tokio::test]
async fn an_address_leaves_out_what_is_already_so() {
    let album = Album::at("a", 7);
    assert_eq!(album.to_string(), "/artists/a/albums/7");
    assert_eq!(album.page(2).page(1).to_string(), "/artists/a/albums/7");
    assert_eq!(
        album.page(2).tab(Tab::Notes).to_string(),
        "/artists/a/albums/7?tab=notes&page=2"
    );
}

#[tokio::test]
async fn a_search_that_does_not_parse_costs_only_itself() {
    let (status, read) = at("/artists/a/albums/7?page=two&tab=notes&near=&utm=x&tags=b").await;
    assert_eq!(status, StatusCode::OK);
    let expected = Album::at("a", 7).tab(Tab::Notes).tags(vec!["b".to_owned()]);
    assert_eq!(read, format!("{expected:?}"));
}

#[tokio::test]
async fn the_path_says_what_its_parameters_are() {
    let (_, read) = at("/artists/a/albums/7?id=8&artist=b").await;
    assert_eq!(read, format!("{:?}", Album::at("a", 7)));
    assert_eq!(at("/artists/a/albums/seven").await.0, StatusCode::NOT_FOUND);
}

/// A browser resolves dot segments, encoded or not, and reads `//` as the start of a host, so a name that is one of
/// them would post to another route.
#[tokio::test]
async fn a_name_no_path_can_hold_leads_nowhere() {
    for name in ["", ".", ".."] {
        let address = Album::at(name, 7).to_string();
        assert_eq!(address, "/artists/%00/albums/7");
        assert_eq!(at(&address).await.0, StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn a_form_says_everything_or_is_refused() {
    let action = Rename::at(7, Tab::Notes).to_string();
    assert_eq!(action, "/albums/7/notes");
    let answered = |text: &str| (StatusCode::OK, text.to_owned());
    assert_eq!(
        send(&action, "title=a+b&quiet=true").await,
        answered("7 Notes a b true")
    );
    assert_eq!(
        send(&action, "title=a&id=8").await,
        answered("7 Notes a false")
    );
    for wrong in ["", "quiet=true", "title=a&quiet=perhaps"] {
        let (status, why) = send(&action, wrong).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{wrong}: {why}");
    }
    assert_eq!(
        send("/albums/7/covers", "title=a").await.0,
        StatusCode::NOT_FOUND
    );
}

#[get("/albums/{id}/{tab}")]
struct Shown {
    id: u32,
    tab: Tab,
}

#[tokio::test]
async fn a_page_and_an_action_can_be_at_one_path() {
    async fn shown(Shown { id, tab }: Shown) -> String {
        format!("{id} {tab:?}")
    }
    let app: Router = Router::new().handle(shown).handle(rename);
    let path = Shown::at(7, Tab::Notes).to_string();
    assert_eq!(path, Rename::at(7, Tab::Notes).to_string());
    let get = Request::get(&path).body(Body::empty()).unwrap();
    let post = Request::post(&path)
        .header("content-type", "application/x-www-form-urlencoded")
        .body("title=a".into())
        .unwrap();
    for (request, expected) in [(get, "7 Notes"), (post, "7 Notes a false")] {
        let response = app.clone().oneshot(request).await.unwrap();
        let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        assert_eq!(body, expected);
    }
}

#[tokio::test]
async fn back_is_to_a_page_of_this_site_or_to_the_other() {
    #[get("/albums")]
    struct List {
        q: String,
    }
    #[post("/star")]
    struct Star;
    async fn star(back: Back, _: Star) -> Redirect {
        back.or(&List::at().q("other"))
    }
    let app: Router = Router::new().handle(star);
    for (from, to) in [
        (Some("https://example.org/albums?q=a+b"), "/albums?q=a+b"),
        (Some("https://example.org"), "/"),
        (
            Some("https://example.org//evil.example/"),
            "/albums?q=other",
        ),
        (
            Some("https://example.org/\\evil.example/"),
            "/albums?q=other",
        ),
        (Some("about:blank"), "/albums?q=other"),
        (None, "/albums?q=other"),
    ] {
        let mut request = Request::post("/star");
        if let Some(from) = from {
            request = request.header("referer", from);
        }
        let request = request.body(Body::empty()).unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.headers()["location"], to, "{from:?}");
    }
}

#[tokio::test]
async fn an_answer_in_place_keeps_its_cookies_and_can_lead_off_the_site() {
    #[post("/checkout")]
    struct Checkout;
    async fn checkout(_: Checkout) -> impl IntoResponse {
        let to = Redirect::to("https://pay.example/7?a=b");
        ([("set-cookie", "order=7")], to)
    }
    let app: Router = Router::new().handle(checkout);
    let request = Request::post("/checkout").header("datastar-request", "true");
    let request = request.body(Body::empty()).unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.headers()["set-cookie"], "order=7");
    assert!(!response.headers().contains_key("location"));
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    assert_eq!(
        body,
        "event: datastar-go\ndata: to https://pay.example/7?a=b\ndata: afresh true\n\n"
    );
}

#[tokio::test]
async fn an_answer_in_place_leads_wherever_a_browser_would_go() {
    #[post("/tag/{status}")]
    struct Tag {
        status: u16,
    }
    async fn tag(Tag { status }: Tag) -> impl IntoResponse {
        let status = StatusCode::from_u16(status).unwrap();
        let to = axum::http::HeaderValue::from_bytes("/tags/café".as_bytes());
        (status, [("location", to.unwrap())])
    }
    let app: Router = Router::new().handle(tag);
    for (status, answered) in [(301, 200), (302, 200), (303, 200), (307, 307), (308, 308)] {
        let request = Request::post(format!("/tag/{status}")).header("datastar-request", "true");
        let request = request.body(Body::empty()).unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status().as_u16(), answered);
        if answered == 200 {
            let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
            assert_eq!(
                body,
                "event: datastar-go\ndata: to /tags/café\n\n".as_bytes()
            );
        }
    }
}

/// Each of these is a name the generated code might have used for itself.
#[test]
fn a_route_can_have_fields_and_types_of_any_name() {
    #[derive(Serialize, Deserialize)]
    struct Path(String);
    #[derive(Serialize, Deserialize, Clone)]
    struct S(String);

    #[expect(dead_code, reason = "nothing handles it")]
    #[post("/files/{path}/{request}/rename")]
    struct Move {
        path: Path,
        request: S,
        name: String,
    }
    #[get("/files/{path}/{parts}")]
    struct File {
        path: S,
        parts: String,
        f: String,
    }
    let to = Move::at(Path("a b".into()), S("c".into()));
    assert_eq!(to.to_string(), "/files/a%20b/c/rename");
    let file = File::at(S("a".into()), "b").f("c");
    assert_eq!(file.to_string(), "/files/a/b?f=c");
}

#[tokio::test]
async fn why_a_page_could_not_be_drawn_is_for_the_application() {
    struct Broken;
    impl View for Broken {
        fn draw(&self) -> askama::Result<String> {
            Err(askama::Error::custom("the password is moss"))
        }
    }
    #[get("/broken")]
    struct Whatever;
    impl Page for Whatever {
        type Cx = ();
        type View = Broken;
        async fn load(&self, (): &()) -> axum::response::Result<Broken> {
            std::future::ready(Ok(Broken)).await
        }
    }
    let app: Router = Router::new().page::<Whatever>();
    let request = Request::get("/broken").body(Body::empty()).unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let DrawError(why) = response.extensions().get().cloned().unwrap();
    assert!(why.to_string().contains("moss"));
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    assert_eq!(body, "This page could not be drawn.");
}

/// What a `<body>` that is not there would have to send.
#[test]
fn a_form_drawn_outside_a_page_is_an_ordinary_one() {
    let form = Rename::at(7, Tab::Notes).form();
    assert_eq!(form.as_str(), r#" method="post" action="/albums/7/notes""#);
}

#[tokio::test]
async fn another_sites_form_is_refused() {
    let post = |headers: &[(&str, &str)]| {
        let mut request = Request::post("/albums/7/notes")
            .header("content-type", "application/x-www-form-urlencoded")
            .header("host", "here.example");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        answer(request.body("title=a".into()).unwrap())
    };
    for own in [
        &[][..],
        &[("sec-fetch-site", "same-origin")],
        &[("sec-fetch-site", "none")],
        &[("origin", "https://here.example")],
    ] {
        assert_eq!(post(own).await.0, StatusCode::OK, "{own:?}");
    }
    // As HTTP/2 has it, with no `Host`.
    let http2 = Request::post("https://here.example/albums/7/notes")
        .header("content-type", "application/x-www-form-urlencoded")
        .header("origin", "https://here.example");
    assert_eq!(
        answer(http2.body("title=a".into()).unwrap()).await.0,
        StatusCode::OK
    );
    for other in [
        &[("sec-fetch-site", "cross-site")][..],
        &[("sec-fetch-site", "same-site")],
        &[
            ("sec-fetch-site", "cross-site"),
            ("origin", "https://here.example"),
        ],
        &[("origin", "https://there.example")],
        &[("origin", "null")],
    ] {
        assert_eq!(post(other).await.0, StatusCode::FORBIDDEN, "{other:?}");
    }
}
