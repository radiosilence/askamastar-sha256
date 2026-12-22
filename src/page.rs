//! A page: an address, what it loads, and what it draws. However it is asked for, it is drawn the same way.

use std::convert::Infallible;
use std::future::Future;
use std::sync::Arc;

use askama_datastar::{Pace, address, events, go, is_datastar, paced};
use axum::extract::{FromRequestParts, OriginalUri, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt as _;
use futures_util::stream::{self, BoxStream, unfold};
use tokio::sync::watch::Receiver;

use crate::here::{Here, within};
use crate::keep::Markup;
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
    /// An error is the answer: a status, a redirect, the application's own error type. In place, a redirect to another
    /// page shows it, and after anything else the browser loads the address itself.
    fn load(
        &self,
        cx: &Self::Cx,
    ) -> impl Future<Output = axum::response::Result<Self::View>> + Send;

    /// When what it shows may have changed. An open page is loaded again at each, four times a second at most, and sent
    /// what differs; a change that touches nothing on the page sends nothing. `None`, the default, is a page that stays
    /// as it was loaded.
    ///
    /// They have to include what the page's own actions change. An action that leads to the page it is on is not followed
    /// by another load, unless its answer sets a cookie: these are what show what it did. `cx` is read from the request
    /// once, when the page opens, so what an action may change is read in [`load`](Self::load) instead.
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

/// Why a template could not be drawn. It is not for whoever asked for the page, who is answered with a bare 500. It is in
/// that response's [`extensions`](axum::http::Extensions), for a layer of the application's to log.
#[derive(Clone, Debug)]
pub struct DrawError(pub Arc<askama::Error>);

/// The answer in place of a page that could not be drawn.
type Instead = Box<Response>;

async fn draw<P: Page>(page: &P, cx: &P::Cx, live: bool) -> Result<Markup, Instead> {
    let view = page
        .load(cx)
        .await
        .map_err(|e| Box::new(Err::<Infallible, _>(e).into_response()))?;
    let here = Here {
        address: page.to_string(),
        live,
    };
    within(here, || view.draw()).map(Markup::new).map_err(|e| {
        let failed = "This page could not be drawn.";
        let mut failed = (StatusCode::INTERNAL_SERVER_ERROR, failed).into_response();
        failed.extensions_mut().insert(DrawError(Arc::new(e)));
        Box::new(failed)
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
    let Some(seen) = seen.map(|seen| seen.to_str().unwrap_or_default().to_owned()) else {
        let answer = answer::<P, S>(&state, &mut parts, None).await;
        return answer.unwrap_or_else(|instead| *instead);
    };
    let at = OriginalUri::from_request_parts(&mut parts, &()).await;
    let at = at.map_or_else(
        |never: Infallible| match never {},
        |OriginalUri(uri)| address(&uri),
    );
    match answer::<P, S>(&state, &mut parts, Some(&seen)).await {
        Ok(response) => response,
        // Datastar asks again after a server's error, waiting longer each time.
        Err(instead) if instead.status().is_server_error() => *instead,
        // It would ask for ever after any other. What was a page is now something else, so the browser is sent to it.
        Err(_) => events([go(&at).into()]),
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
    let Some(seen) = seen else {
        let markup = draw(&page, &cx, changes.is_some()).await?;
        return Ok(markup.whole().into_response());
    };
    let Some(changes) = changes else {
        // Which Datastar takes for the end of it, where it asks again after anything else.
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    let markup = draw(&page, &cx, true).await?;
    let version = markup.version();
    let first = (version != seen).then(|| markup.whole().patch().id(version));
    let changes = Box::pin(paced(changes, Pace::default()));
    let following = (page, cx, Drawn::new(markup), changes);
    let rest = unfold(following, |following| async {
        let (page, cx, drawn, mut changes) = following;
        loop {
            changes.next().await?;
            // Datastar opens the stream again in a second, and is told why then. Whoever deleted what the page shows is
            // on their way to another by that time, and should not be sent back to see it gone.
            let markup = draw(&page, &cx, true).await.ok()?;
            let Some((now, events)) = drawn.next(markup) else {
                continue;
            };
            return Some((stream::iter(events), (page, cx, now, changes)));
        }
    });
    Ok(askama_datastar::stream(
        stream::iter(first).chain(rest.flatten()),
    ))
}
