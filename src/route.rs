//! Routes and addresses: a struct read from a request, and written back as the address that would make it.

use std::borrow::Cow;
use std::fmt;

use askama_datastar::Html;
use axum::extract::{FromRequest as _, FromRequestParts as _, RawForm, RawPathParams, Request};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::MethodFilter;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::here::{Relation, relation};

/// A path, its method, and what a request to it says. [`get`](macro@crate::get) and [`post`](macro@crate::post)
/// implement it.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a route",
    note = "a route is a struct under `#[askamastar::get(\"/path\")]` or `#[askamastar::post(\"/path\")]`"
)]
pub trait Route: Sized {
    /// The path as axum's router takes it, parameters in braces.
    const PATH: &'static str;
    #[doc(hidden)]
    const METHOD: MethodFilter;
    /// The fields the path does not name.
    #[doc(hidden)]
    const KEYS: &'static [&'static str];
}

/// The address of a page. [`get`](macro@crate::get) implements it.
pub trait Address: Route + Serialize + DeserializeOwned + Clone + fmt::Display {
    #[doc(hidden)]
    fn path(&self) -> String;
    /// The same path with nothing searched for.
    #[doc(hidden)]
    #[must_use]
    fn plain(&self) -> Self;

    /// The attributes of a link here: `<a{{ Album::at(id).link() }}>`.
    ///
    /// It is a real `href`. Where the page's `<body>` has [`body`](crate::body)'s attributes, a plain click loads the
    /// page in place, and a click with a modifier is the browser's.
    ///
    /// A link to the address being drawn has `aria-current="page"`. One to an address it is inside, a path above it or
    /// the same page with less searched for, has `aria-current="true"`.
    #[must_use]
    fn link(&self) -> Html {
        let to = self.to_string();
        let current = match relation(&to) {
            Relation::Same => " aria-current=\"page\"",
            Relation::Inside => " aria-current=\"true\"",
            Relation::Elsewhere => "",
        };
        // Everything else HTML has a meaning for is percent-encoded in an address.
        let href = if to.contains('&') {
            to.replace('&', "&#38;")
        } else {
            to
        };
        Html::trusted(format!(" href=\"{href}\" data-visit{current}"))
    }

    /// The attributes of a form that searches this page: `<form{{ at.form() }}>`. The address's constants name its
    /// fields: `<input name="{{ Albums::Q }}" value="{{ at.q }}">`.
    ///
    /// It goes to the address its fields describe and no other, so a part of the search that should outlast it is an
    /// `<input type="hidden">`.
    #[must_use]
    fn form(&self) -> Html {
        Html::trusted(format!(" action=\"{}\" data-visit", self.path()))
    }

    /// [`form`](Self::form)'s attributes, for a form that also searches as its fields change. The address keeps up,
    /// without an entry in the history for every letter.
    #[must_use]
    fn live_form(&self) -> Html {
        Html::trusted(format!(" action=\"{}\" data-visit=\"live\"", self.path()))
    }

    /// The answer to an action that leaves the person here: a 303, which a browser and Datastar both follow to the
    /// page.
    fn redirect(&self) -> Redirect {
        Redirect::to(&self.to_string())
    }
}

/// A request a route could not be read from.
#[derive(Debug)]
pub struct Refused(StatusCode, Cow<'static, str>);

impl Refused {
    fn nowhere() -> Self {
        Self(StatusCode::NOT_FOUND, "There is nothing here.".into())
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        (self.0, self.1).into_response()
    }
}

/// All but RFC 3986's unreserved characters.
const RESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// What stands for a value no segment can hold. A browser resolves `.` and `..` away however they are encoded, and an
/// empty first segment makes `//`, which names another host: each would send the request to some other route.
const NOTHING: &str = "\0";

/// Writes `value` as one segment of a path.
///
/// # Panics
///
/// If `value` is not one value to serde, such as a struct: a path has nowhere to put it.
pub fn segment(path: &mut String, value: &impl Serialize) {
    let written = serde_html_form::to_string([("", value)])
        .expect("a parameter in a path is one value: text, a number or a unit variant");
    // Most are numbers and words, which are written as they are.
    if let Some(plain) = written.strip_prefix('=')
        && !plain.is_empty()
        && plain
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        path.push_str(plain);
        return;
    }
    let pair = form_urlencoded::parse(written.as_bytes()).next();
    let text = match pair.as_ref().map_or("", |(_, value)| value) {
        "" | "." | ".." => NOTHING,
        text => text,
    };
    path.extend(utf8_percent_encode(text, RESERVED));
}

type Pairs = Vec<(String, String)>;

fn pairs(query: &[u8]) -> Pairs {
    form_urlencoded::parse(query).into_owned().collect()
}

/// `at` as an address: its path, and what of its search is not the default.
///
/// # Panics
///
/// If a field of the search is not a value, or a list of them, to serde: a query has nowhere to put it.
pub fn address<A: Address>(at: &A) -> String {
    if A::KEYS.is_empty() {
        return at.path();
    }
    let query = |at: &A| {
        let query = serde_html_form::to_string(at);
        pairs(
            query
                .expect("a field of a search is one value or a list of them")
                .as_bytes(),
        )
    };
    let (set, plain) = (query(at), query(&at.plain()));
    let mut written = form_urlencoded::Serializer::new(String::new());
    for key in A::KEYS {
        let values = |pairs: &Pairs| -> Vec<String> {
            let of = pairs.iter().filter(|(k, _)| k == key);
            of.map(|(_, value)| value.clone()).collect()
        };
        let of = values(&set);
        if of != values(&plain) {
            written.extend_pairs(of.iter().map(|value| (key, value)));
        }
    }
    let (path, query) = (at.path(), written.finish());
    if query.is_empty() {
        path
    } else {
        format!("{path}?{query}")
    }
}

fn read<T: DeserializeOwned>(pairs: &[&(String, String)]) -> Result<T, serde_html_form::de::Error> {
    let mut text = form_urlencoded::Serializer::new(String::new());
    text.extend_pairs(pairs.iter().map(|(k, v)| (k, v)));
    serde_html_form::from_str(&text.finish())
}

async fn params<T: Route>(parts: &mut Parts) -> Result<Pairs, Refused> {
    if !T::PATH.contains('{') {
        return Ok(Pairs::new());
    }
    let params = RawPathParams::from_request_parts(parts, &()).await;
    let params: Pairs = params
        .map_err(|_| Refused::nowhere())?
        .iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    if params.iter().any(|(_, value)| value == NOTHING) {
        return Err(Refused::nowhere());
    }
    Ok(params)
}

/// A route from its path and query. What the query says wrongly is left out, so that its default stands.
///
/// # Errors
///
/// If the path does not parse.
pub async fn from_address<T: Route + DeserializeOwned>(parts: &mut Parts) -> Result<T, Refused> {
    let params = params::<T>(parts).await?;
    let mut query = pairs(parts.uri.query().unwrap_or_default().as_bytes());
    // A parameter is what the path says it is, whatever the query says.
    query.retain(|(key, _)| T::KEYS.contains(&key.as_str()));

    if let Ok(route) = read(&params.iter().chain(&query).collect::<Vec<_>>()) {
        return Ok(route);
    }
    let mut kept: Vec<_> = params.iter().collect();
    for key in T::KEYS {
        let mut with = kept.clone();
        with.extend(query.iter().filter(|(k, _)| k == key));
        if read::<T>(&with).is_ok() {
            kept = with;
        }
    }
    read(&kept).map_err(|_| Refused::nowhere())
}

/// A route from its path and the form posted to it, which must say everything. `P` is what the path says by itself.
///
/// # Errors
///
/// If the path does not parse, the form cannot be read, or the form leaves something out or says it wrongly.
pub async fn from_form<T, P>(request: Request) -> Result<T, Refused>
where
    T: Route + DeserializeOwned,
    P: DeserializeOwned,
{
    let (mut parts, body) = request.into_parts();
    let params = params::<T>(&mut parts).await?;
    read::<P>(&params.iter().collect::<Vec<_>>()).map_err(|_| Refused::nowhere())?;
    let form = RawForm::from_request(Request::from_parts(parts, body), &()).await;
    let RawForm(form) = form.map_err(|e| Refused(e.status(), e.body_text().into()))?;
    let mut form = pairs(&form);
    form.retain(|(key, _)| T::KEYS.contains(&key.as_str()));
    read(&params.iter().chain(&form).collect::<Vec<_>>())
        .map_err(|e| Refused(StatusCode::UNPROCESSABLE_ENTITY, e.to_string().into()))
}
