#![doc = include_str!("../README.md")]

// The macros name this crate as its users do, and its own tests use them.
extern crate self as askamastar;

mod action;
mod arg;
mod body;
mod here;
mod page;
mod route;
mod router;
mod view;

pub use action::Action;
pub use arg::Arg;
pub use body::{body, head};
pub use page::{Changes, Page, watch};
pub use route::{Address, Refused, Route};
pub use router::{Handles, RouterExt};
pub use view::{Drawn, View};

/// The address of a page.
///
/// ```
/// use askamastar::{Address, get};
///
/// #[get("/artists/{artist}/albums")]
/// struct Albums {
///     artist: String,
///     q: String,
///     #[default(1)]
///     page: u32,
/// }
///
/// let albums = Albums::at("Burial");
/// assert_eq!(albums.to_string(), "/artists/Burial/albums");
/// assert_eq!(
///     albums.q("true love").page(2).to_string(),
///     "/artists/Burial/albums?q=true+love&page=2",
/// );
/// ```
///
/// A field the path names in braces is read from it. The others are the page's search, each its type's default, or its
/// `#[default(…)]`, when the address leaves it out. One set to its default is left out of the address, so a page has
/// one address however it was reached. One that does not parse is its default too, and the rest stand.
///
/// The struct is what a handler or a [`Page`] is given, and what writes the address. It has:
///
/// - `at`, taking the path's parameters in the path's order: the address with nothing searched for.
/// - a method for each field of the search, giving the same address with that field changed.
/// - a constant for each, `Albums::PAGE`, holding the name a form sends it under.
/// - [`link`](Address::link) and [`form`](Address::form), which write it into a template.
///
/// Every field is read and written with serde. `Clone`, `Serialize` and `Deserialize` are derived. A path parameter
/// that does not parse names a page that is not there, and answers 404.
///
/// A path naming something the struct does not have fails to compile:
///
/// ```compile_fail
/// #[askamastar::get("/albums/{id}")]
/// struct Album {
///     album: u32,
/// }
/// ```
pub use askamastar_macros::get;

/// An action: where a form posts, and what it says.
///
/// ```
/// use askamastar::post;
///
/// #[post("/albums/{id}/rename")]
/// struct Rename {
///     id: u32,
///     title: String,
/// }
///
/// assert_eq!(Rename::at(7).to_string(), "/albums/7/rename");
/// assert_eq!(Rename::TITLE, "title");
/// ```
///
/// The path's parameters are read from it and the other fields from the form. A form that leaves one out, unless the
/// field has a `#[default(…)]`, or sends one that does not parse, is answered with 422. A handler takes the struct, and
/// [`RouterExt::handle`] puts it at the path. A struct with fields for a form is its handler's last argument, as axum
/// has it for anything that reads a body.
///
/// `at` gives the [`Action`] a template writes on a `<form>`.
pub use askamastar_macros::post;

/// What a page draws: a struct and its Askama template, named by its path under `templates/`.
///
/// ```ignore
/// #[view("album.html")]
/// struct AlbumView {
///     layout: Layout, // for the `layout.html` the template extends
///     at: Album,
///     tracks: Vec<Track>,
/// }
/// ```
///
/// It derives [`askama::Template`](https://docs.rs/askama), and finds the template's regions as it is built: each
/// `{% block %}`, in it or in a template it extends, that opens with an element whose `id` the template writes out. When
/// what a page shows changes, the regions that differ are sent alone, and a change anywhere else sends the whole page.
///
/// A region is drawn by itself, so it uses only the struct's fields, not a variable the template sets outside it.
/// Everything at its top level needs an `id`, since that is how Datastar finds what to replace.
pub use askamastar_macros::view;

#[doc(hidden)]
pub mod __private {
    pub use crate::action::action;
    pub use crate::route::{address, from_address, from_form, segment};
    pub use crate::view::drawn;
    pub use {askama, axum, serde};
}
