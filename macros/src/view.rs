//! `#[view]`: a template, and the page it draws.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{ItemStruct, LitStr};

pub fn expand(path: &LitStr, item: &ItemStruct) -> TokenStream {
    let name = &item.ident;
    let (generics, types, bounds) = item.generics.split_for_impl();
    quote! {
        #[derive(::askamastar::__private::askama::Template)]
        #[template(path = #path, askama = ::askamastar::__private::askama)]
        #item

        impl #generics ::askamastar::View for #name #types #bounds {
            fn draw(&self) -> ::askamastar::__private::askama::Result<::std::string::String> {
                ::askamastar::__private::askama::Template::render(self)
            }
        }
    }
}
