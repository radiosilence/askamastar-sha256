//! The macros of [askamastar](https://docs.rs/askamastar), which re-exports and documents them.

use proc_macro::TokenStream;
use syn::{ItemStruct, LitStr, parse_macro_input};

mod route;
mod view;

/// A page's address: `#[get("/albums/{id}")]`. Documented in `askamastar`.
#[proc_macro_attribute]
pub fn get(path: TokenStream, item: TokenStream) -> TokenStream {
    let path = parse_macro_input!(path as LitStr);
    let item = parse_macro_input!(item as ItemStruct);
    route::expand(route::Method::Get, &path, item)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// An action and what its form sends: `#[post("/albums/{id}/rename")]`. Documented in `askamastar`.
#[proc_macro_attribute]
pub fn post(path: TokenStream, item: TokenStream) -> TokenStream {
    let path = parse_macro_input!(path as LitStr);
    let item = parse_macro_input!(item as ItemStruct);
    route::expand(route::Method::Post, &path, item)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// What a page draws: `#[view("album.html")]`. Documented in `askamastar`.
#[proc_macro_attribute]
pub fn view(path: TokenStream, item: TokenStream) -> TokenStream {
    let path = parse_macro_input!(path as LitStr);
    let item = parse_macro_input!(item as ItemStruct);
    view::expand(&path, &item)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
