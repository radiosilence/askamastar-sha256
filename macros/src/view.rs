//! `#[view]`: a template, and which of its blocks can be sent alone.
//!
//! Datastar finds what a patch replaces by its id, so a block that is one element, whose id is written in the template,
//! is a region of the page. They are read out of the templates here, when the program is built, by the parser
//! askama reads them with.

use std::collections::HashSet;
use std::fmt::Display;
use std::path::PathBuf;

use askama_parser::{Ast, Node, Syntax};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Error, ItemStruct, LitStr, Result};

pub fn expand(path: &LitStr, item: &ItemStruct) -> Result<TokenStream> {
    let root = std::env::var("CARGO_MANIFEST_DIR").map_or_else(|_| PathBuf::new(), PathBuf::from);
    let templates = root.join("templates");
    let mut regions = Vec::new();
    let (mut seen, mut read) = (HashSet::new(), HashSet::new());
    let mut foreign = HashSet::new();
    // From the template to what it extends: a block it writes takes the place of the one it extends has.
    let mut next = Some(templates.join(path.value()));
    while let Some(file) = next.take() {
        if !read.insert(file.clone()) {
            break; // askama says what is wrong with a template that extends itself.
        }
        let wrong = |e: &dyn Display| Error::new(path.span(), format!("{}: {e}", file.display()));
        let source = std::fs::read_to_string(&file).map_err(|e| wrong(&e))?;
        let ast = Ast::from_str(&source, Some(file.as_path().into()), &Syntax::default())
            .map_err(|e| wrong(&e))?;
        // askama looks beside the template first, then where all of them are.
        next = extends(ast.nodes()).map(|parent| {
            let beside = file.with_file_name(parent);
            if beside.exists() {
                beside
            } else {
                templates.join(parent)
            }
        });
        blocks(ast.nodes(), &mut false, &mut |name, nodes, in_foreign| {
            if in_foreign {
                foreign.insert(name.to_owned());
            }
            if seen.insert(name.to_owned()) && is_element(nodes) {
                regions.push(name.to_owned());
            }
        });
    }
    // Any of the templates may be the one that puts the block inside a drawing.
    regions.retain(|region| !foreign.contains(region));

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

/// Every block in `nodes`, the ones inside others too, and whether each is inside a drawing. A block inside a condition
/// or a loop is not looked for: what is around it decides whether it is on the page at all, so it is not a region of its
/// own.
///
/// An element of an `<svg>` or a `<math>` sent by itself is read as HTML, and draws nothing, so `foreign` is kept as the
/// template goes in and out of them.
fn blocks<'a>(
    nodes: &[Box<Node<'a>>],
    foreign: &mut bool,
    found: &mut impl FnMut(&'a str, &[Box<Node<'a>>], bool),
) {
    for node in nodes {
        if let Node::BlockDef(block) = &**node {
            found(*block.name, &block.nodes, *foreign);
            blocks(&block.nodes, foreign, found);
        } else {
            let html = text(std::slice::from_ref(node), true).to_ascii_lowercase();
            let opened = html.rfind("<svg").max(html.rfind("<math"));
            let closed = html.rfind("</svg").max(html.rfind("</math"));
            if opened != closed {
                *foreign = opened > closed;
            }
        }
    }
}

/// Stands in a template's text for what is only known as the page is drawn.
const DRAWN: char = '\0';

/// What a template writes itself: what it always does, or with `every` branch of its conditions and loops as well, one
/// after another.
fn text(nodes: &[Box<Node<'_>>], every: bool) -> String {
    let mut out = String::new();
    for node in nodes {
        match &**node {
            Node::Lit(lit) => out.extend([*lit.lws, *lit.val, *lit.rws]),
            Node::Raw(raw) => out.extend([*raw.lit.lws, *raw.lit.val, *raw.lit.rws]),
            Node::Comment(_) => {}
            Node::BlockDef(block) => out.push_str(&text(&block.nodes, every)),
            Node::If(of) if every => out.extend(of.branches.iter().map(|b| text(&b.nodes, every))),
            Node::Match(of) if every => out.extend(of.arms.iter().map(|a| text(&a.nodes, every))),
            Node::Loop(of) if every => {
                out.extend([&of.body, &of.else_nodes].map(|nodes| text(nodes, every)));
            }
            _ => out.push(DRAWN),
        }
    }
    out.replace(|c: char| c.is_whitespace(), " ")
}

/// Whether a block is always one element and nothing beside it, with an id the template writes itself. Datastar would
/// not find an element that was not there before, nor remove one that no longer is, nor place one that has no id. A
/// block this cannot tell of is not a region, which costs a larger patch and loses nothing.
fn is_element(nodes: &[Box<Node<'_>>]) -> bool {
    let (always, html) = (text(nodes, false), text(nodes, true));
    let (always, html) = (always.trim(), html.trim());
    let ends_name = |c: char| !(c.is_ascii_alphanumeric() || c == '-');
    let Some((name, _)) = always
        .strip_prefix('<')
        .and_then(|rest| rest.split_once(ends_name))
    else {
        return false;
    };
    let tag = always.split('>').next().unwrap_or_default();
    let id = tag
        .split_once(" id=\"")
        .and_then(|(_, rest)| rest.split_once('"'));
    if name.is_empty()
        || !always.ends_with(&format!("</{name}>"))
        || !id.is_some_and(|(id, _)| !id.is_empty() && !id.contains(DRAWN))
    {
        return false;
    }
    // It ends where as many of its tags have closed as opened.
    let mut open = 0_usize;
    for (at, _) in html.match_indices('<') {
        let rest = &html[at + 1..];
        let (closes, rest) = rest
            .strip_prefix('/')
            .map_or((false, rest), |rest| (true, rest));
        if !rest
            .strip_prefix(name)
            .is_some_and(|rest| rest.starts_with(ends_name))
        {
            continue;
        }
        if !closes {
            open += 1;
        } else if open > 1 {
            open -= 1;
        } else {
            return rest
                .split_once('>')
                .is_some_and(|(_, after)| after.is_empty());
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use askama_parser::{Ast, Syntax};

    use super::{blocks, is_element};

    fn regions(template: &str) -> Vec<String> {
        let ast = Ast::from_str(template, None, &Syntax::default()).unwrap();
        let mut found = Vec::new();
        blocks(ast.nodes(), &mut false, &mut |name, nodes, foreign| {
            if is_element(nodes) && !foreign {
                found.push(name.to_owned());
            }
        });
        found
    }

    fn is_region(block: &str) -> bool {
        regions(&format!("{{% block it %}}{block}{{% endblock %}}")) == ["it"]
    }

    #[test]
    fn a_block_that_is_one_element_with_an_id_is_a_region() {
        for block in [
            r#"<ul id="list"></ul>"#,
            "\n  {# why #}\n  <ul class=\"a {{ b }}\"\n    id=\"list\">{% for i in all %}<li>{{ i }}</li>{% endfor %}</ul>\n",
            r#"<div id="a"><div>{% if b %}<div></div>{% else %}{{ c }}{% endif %}</div></div>"#,
            r#"<my-list id="a"><my></my></my-list>"#,
        ] {
            assert!(is_region(block), "{block}");
        }
    }

    /// Datastar would drop part of these, or look for an id the page does not have.
    #[test]
    fn a_block_that_datastar_could_not_put_back_whole_is_not() {
        for block in [
            "",
            "text",
            "{{ drawn }}",
            "<ul></ul>",
            r#"<ul data-id="list"></ul>"#,
            r#"<li id="row-{{ i }}"></li>"#,
            r#"<ul id="list"></ul><p>beside it</p>"#,
            r#"<ul id="list"></ul><ul id="other"></ul>"#,
            r#"<ul id="list"></ul>{{ drawn }}"#,
            r#"<b id="a">{% if b %}</b><b>{% endif %}</b>"#,
            r#"{% if a %}<p id="a">{% else %}<p id="a" class="b">{% endif %}</p>"#,
            r#"<input id="a">"#,
            r#"{% if a %}<p id="a"></p>{% endif %}"#,
            r#" {% for i in all %}<p id="a"></p>{% endfor %} "#,
            r#"<p {% if a %} id="a"{% endif %}></p>"#,
            r#"<p id="a">{% if a %}</p>{% endif %}"#,
        ] {
            assert!(!is_region(block), "{block}");
        }
    }

    #[test]
    fn a_region_can_be_inside_another_but_not_inside_a_condition() {
        let template = r#"
            {% block a %}<i id="a">{% block b %}<b id="b"></b>{% endblock %}</i>{% endblock %}
            {% if c %}{% block d %}<b id="d"></b>{% endblock %}{% endif %}"#;
        assert_eq!(regions(template), ["a", "b"]);
    }

    #[test]
    fn a_region_can_be_a_drawing_but_not_part_of_one() {
        let template = r#"
            {% block chart %}<svg id="chart">{% block bars %}<g id="bars"></g>{% endblock %}</svg>{% endblock %}
            <svg>{% if c %}<g>{% endif %}{% block line %}<g id="line"></g>{% endblock %}</svg>
            {% block after %}<p id="after"></p>{% endblock %}"#;
        assert_eq!(regions(template), ["chart", "after"]);
    }
}
