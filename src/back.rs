//! Back to the page a form was sent from.

use std::convert::Infallible;
use std::future::{Future, ready};

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::uri::PathAndQuery;
use axum::http::{Uri, header};
use axum::response::Redirect;

use crate::Address;

/// The page an action was asked for on, for a handler that leaves the person there, with whatever they had searched
/// for:
///
/// ```
/// use askamastar::{Address, Back, get, post};
/// use axum::{extract::State, response::Redirect};
///
/// #[get("/albums")]
/// struct Albums {
///     q: String,
/// }
///
/// #[post("/albums/{id}/star")]
/// struct Star {
///     id: u32,
/// }
///
/// async fn star(State(app): State<()>, back: Back, Star { id }: Star) -> Redirect {
///     back.or(&Albums::at())
/// }
/// ```
///
/// It is the request's `Referer`, less the site's name, so it leads nowhere but this site. A browser leaves it out under
/// a `Referrer-Policy` of `no-referrer`. An action that takes away the page it is asked for on redirects somewhere else.
#[derive(Clone, Debug)]
pub struct Back(Option<String>);

impl Back {
    /// Back to that page, or to `other` if the browser did not say.
    pub fn or(self, other: &impl Address) -> Redirect {
        self.0
            .map_or_else(|| other.redirect(), |at| Redirect::to(&at))
    }
}

impl<S: Sync> FromRequestParts<S> for Back {
    type Rejection = Infallible;

    fn from_request_parts(
        parts: &mut Parts,
        _: &S,
    ) -> impl Future<Output = Result<Self, Infallible>> + Send {
        let from = parts.headers.get(header::REFERER);
        let from = from.and_then(|from| Uri::try_from(from.as_bytes()).ok());
        let at = from.as_ref().and_then(Uri::path_and_query);
        let at = at.map(PathAndQuery::as_str).filter(|at| {
            // `//host` and `/\host` are addresses on another site.
            let rest = at.strip_prefix('/');
            rest.is_some_and(|rest| !rest.starts_with(['/', '\\']))
        });
        ready(Ok(Self(at.map(str::to_owned))))
    }
}
