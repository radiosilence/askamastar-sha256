//! `#[view]`: a template, and which of its blocks can be sent alone.
//!
//! Datastar finds what a patch replaces by its id, so a block that opens with an element whose id is written in the
//! template is a region of the page. They are read out of the templates here, when the program is built, by the parser
//! askama reads them with.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use askama_parser::{Ast, Node, Syntax};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Error, ItemStruct, LitStr, Result};

pub fn expand(path: &LitStr, item: &ItemStruct) -> Result<TokenStream> {
    let root = std::env::var("CARGO_MANIFEST_DIR").map_or_else(|_| PathBuf::new(), PathBuf::from);
    let templates = root.join("templates");
    let mut regions = Vec::new();
    let (mut seen, mut read) = (HashSet::new(), HashSet::new());
    // From the template to what it extends: a block it writes takes the place of the one it extends has.
    let mut next = Some(path.value());
    while let Some(file) = next.take() {
        if !read.insert(file.clone()) {
            break; // askama says what is wrong with a template that extends itself.
        }
        let source = std::fs::read_to_string(templates.join(&file)).map_err(|e| {
            let at = templates.join(&file);
            Error::new(path.span(), format!("reading {}: {e}", at.display()))
        })?;
        let ast = Ast::from_str(&source, Some(Path::new(&file).into()), &Syntax::default())
            .map_err(|e| Error::new(path.span(), format!("{file}: {e}")))?;
        next = extends(ast.nodes()).map(ToOwned::to_owned);
        blocks(ast.nodes(), &mut |name, nodes| {
            if seen.insert(name.to_owned()) && has_id(nodes) {
                regions.push(name.to_owned());
            }
        });
    }

    let name = &item.ident;
    let (generics, types, bounds) = item.generics.split_for_impl();
    let draws = regions.iter().map(|region| format_ident!("as_{region}"));
    let blocks = (!regions.is_empty()).then(|| quote!(, blocks = [#(#regions),*]));
    Ok(quote! {
        #[derive(::askamastar::__private::askama::Template)]
        #[template(path = #path, askama = ::askamastar::__private::askama #blocks)]
        #item

        impl #generics ::askamastar::View for #name #types #bounds {
            fn draw(&self) -> ::askamastar::__private::askama::Result<::askamastar::Drawn> {
                use ::askamastar::__private::askama::Template as _;
                ::core::result::Result::Ok(::askamastar::__private::drawn(
                    self.render()?,
                    ::std::vec![#(self.#draws().render()?),*],
                ))
            }
        }
    })
}

fn extends<'a>(nodes: &[Box<Node<'a>>]) -> Option<&'a str> {
    nodes.iter().find_map(|node| match &**node {
        Node::Extends(extends) => Some(extends.path),
        _ => None,
    })
}

/// Every block in `nodes`, the ones inside others too. A block inside a condition or a loop is not looked for: what is
/// around it decides whether it is on the page at all, so it is not a region of its own.
fn blocks<'a>(nodes: &[Box<Node<'a>>], found: &mut impl FnMut(&'a str, &[Box<Node<'a>>])) {
    for node in nodes {
        if let Node::BlockDef(block) = &**node {
            found(*block.name, &block.nodes);
            blocks(&block.nodes, found);
        }
    }
}

/// Whether a block opens with an element that has an id, and one the template writes itself: an id worked out as the
/// page is drawn can change, and then nothing on the page answers to the new one.
fn has_id(nodes: &[Box<Node<'_>>]) -> bool {
    const DRAWN: char = '\0';
    let mut tag = String::new();
    for node in nodes {
        match &**node {
            Node::Lit(lit) => {
                tag.push_str(*lit.lws);
                tag.push_str(*lit.val);
                tag.push_str(*lit.rws);
            }
            Node::Comment(_) => {}
            _ => tag.push(DRAWN),
        }
        if tag.contains('>') {
            break;
        }
    }
    let tag = tag.trim_start().split('>').next().unwrap_or_default();
    tag.starts_with('<')
        && tag
            .split_once(" id=\"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .is_some_and(|(id, _)| !id.is_empty() && !id.contains(DRAWN))
}
