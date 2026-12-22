//! A page: an address, what it loads, and what it draws. However it is asked for, it is drawn the same way.

use std::convert::Infallible;
use std::future::Future;

use askama_datastar::{Html, Pace, PatchElements, address, events, go, is_datastar, paced};
use axum::extract::{FromRequestParts, OriginalUri, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt as _;
use futures_util::stream::{self, BoxStream, unfold};
use tokio::sync::watch::Receiver;

use crate::here::{Here, within};
use crate::view::Drawn;
use crate::{Address, View};

/// When to look at a page's data again.
pub type Changes = BoxStream<'static, ()>;

/// What is at an [`Address`].
///
/// ```ignore
/// impl Page for Album {
///     type Cx = State<App>;
///     type View = AlbumView;
///
///     async fn load(&self, cx: &State<App>) -> axum::response::Result<AlbumView> {
///         let album = cx.albums.get(self.id).ok_or(StatusCode::NOT_FOUND)?;
///         Ok(AlbumView { layout: Layout::of(cx), at: self.clone(), album })
///     }
///
///     fn changes(&self, cx: &State<App>) -> Option<Changes> {
///         Some(watch(cx.albums.changed.subscribe()))
///     }
/// }
/// ```
///
/// What it draws depends on its address and what it loads, and nothing else. A browser asking for the address, a link
/// followed in place and a change to the data are all answered by [`load`](Self::load), so there is no second way of
/// drawing it to keep in step.
pub trait Page: Address + Send + Sync + 'static {
    /// What it needs of the request: axum's `State<App>`, or an extractor of the application's own that reads the
    /// session too. One that refuses the request, as when nobody is signed in, answers it.
    type Cx: Send + Sync + 'static;
    /// What it draws.
    type View: View + Send;

    /// Reads what the page shows.
    ///
    /// An error is the answer: a status, a redirect, the application's own error type. A page asked for in place is
    /// then loaded whole, so that the browser itself gets the redirect, or the error's page with its status.
    fn load(
        &self,
        cx: &Self::Cx,
    ) -> impl Future<Output = axum::response::Result<Self::View>> + Send;

    /// When what it shows may have changed. An open page is loaded again at each, four times a second at most, and sent
    /// what differs; a change that touches nothing on the page sends nothing. `None`, the default, is a page that stays
    /// as it was loaded.
    fn changes(&self, cx: &Self::Cx) -> Option<Changes> {
        let _ = cx;
        None
    }
}

/// The changes of a [`watch`](tokio::sync::watch) channel: one for each value sent, or for several sent at once.
pub fn watch<T: Send + Sync + 'static>(changed: Receiver<T>) -> Changes {
    unfold(changed, |mut changed| async {
        changed.changed().await.ok()?;
        Some(((), changed))
    })
    .boxed()
}

/// The answer in place of a page that could not be drawn.
type Instead = Box<Response>;

async fn draw<P: Page>(page: &P, cx: &P::Cx, live: bool) -> Result<Drawn, Instead> {
    let view = page
        .load(cx)
        .await
        .map_err(|e| Box::new(Err::<Infallible, _>(e).into_response()))?;
    let here = Here {
        address: page.to_string(),
        live,
    };
    within(here, || view.draw()).map_err(|e| {
        let failed = (StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
        Box::new(failed.into_response())
    })
}

/// Answers for a page: whole, whether a browser asks or the page before it does, or as a stream of what has changed
/// since the version of it named in `Last-Event-ID`.
pub async fn serve<P, S>(State(state): State<S>, mut parts: Parts) -> Response
where
    P: Page + FromRequestParts<S, Rejection: IntoResponse>,
    P::Cx: FromRequestParts<S, Rejection: IntoResponse>,
    S: Send + Sync,
{
    let in_place = is_datastar(&parts.headers);
    let seen = parts.headers.get("last-event-id").filter(|_| in_place);
    let seen = seen.map(|seen| seen.to_str().unwrap_or_default().to_owned());
    let at = address(
        &OriginalUri::from_request_parts(&mut parts, &())
            .await
            .map_or_else(|never: Infallible| match never {}, |OriginalUri(uri)| uri),
    );
    match answer::<P, S>(&state, &mut parts, seen.as_deref()).await {
        Ok(response) => response,
        // Datastar asks for a stream again after a server's error, waiting longer each time.
        Err(instead) if seen.is_some() && instead.status().is_server_error() => *instead,
        // It shows nothing of any other answer but a 200, and follows a redirect without saying where to. The browser
        // does both properly, so it is sent to ask.
        Err(_) if in_place => events([go(&at).into()]),
        Err(instead) => *instead,
    }
}

async fn answer<P, S>(state: &S, parts: &mut Parts, seen: Option<&str>) -> Result<Response, Instead>
where
    P: Page + FromRequestParts<S, Rejection: IntoResponse>,
    P::Cx: FromRequestParts<S, Rejection: IntoResponse>,
    S: Send + Sync,
{
    let page = P::from_request_parts(parts, state)
        .await
        .map_err(|e| Box::new(e.into_response()))?;
    let cx = P::Cx::from_request_parts(parts, state)
        .await
        .map_err(|e| Box::new(e.into_response()))?;
    // Before the page is loaded, so that a change while it loads is drawn after it, not missed.
    let changes = page.changes(&cx);
    let drawn = draw(&page, &cx, changes.is_some()).await?;
    let Some(seen) = seen else {
        return Ok(drawn.page().into_response());
    };
    let Some(changes) = changes else {
        // Which Datastar takes for the end of it, where it asks again after anything else.
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    let first = (drawn.version() != seen).then(|| event(&drawn.page(), &drawn));
    let changes = Box::pin(paced(changes, Pace::default()));
    let rest = unfold((page, cx, drawn, changes), |following| async {
        let (page, cx, drawn, mut changes) = following;
        loop {
            changes.next().await?;
            match draw(&page, &cx, true).await {
                Ok(now) if now == drawn => {}
                Ok(now) => {
                    let sent = event(&now.since(&drawn), &now);
                    return Some((sent, (page, cx, now, changes)));
                }
                // Datastar opens the stream again in a second, and is told why then. Whoever deleted what the page shows
                // is on their way to another by that time, and should not be sent back to see it gone.
                Err(_) => return None,
            }
        }
    });
    Ok(askama_datastar::stream(stream::iter(first).chain(rest)))
}

/// One event whatever `html` holds, so that the version it brings is of a page that has all of it.
fn event(html: &Html, drawn: &Drawn) -> PatchElements {
    html.patch().id(drawn.version())
}
