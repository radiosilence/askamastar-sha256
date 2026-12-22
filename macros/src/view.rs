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
    let mut found = Found::default();
    let mut read = HashSet::new();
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
        found.read(ast.nodes(), None, &mut String::new());
    }
    let regions = found.regions();

    let name = &item.ident;
    let (generics, types, bounds) = item.generics.split_for_impl();
    let count = regions.len();
    let draws = regions.iter().enumerate().map(|(i, region)| {
        let block = format_ident!("as_{region}");
        quote!(#i => self.#block().render(),)
    });
    let blocks = (!regions.is_empty()).then(|| quote!(, blocks = [#(#regions),*]));
    Ok(quote! {
        #[derive(::askamastar::__private::askama::Template)]
        #[template(path = #path, askama = ::askamastar::__private::askama #blocks)]
        #item

        impl #generics ::askamastar::View for #name #types #bounds {
            const REGIONS: ::core::primitive::usize = #count;

            fn draw(&self) -> ::askamastar::__private::askama::Result<::std::string::String> {
                use ::askamastar::__private::askama::Template as _;
                self.render()
            }

            fn region(
                &self,
                region: ::core::primitive::usize,
            ) -> ::askamastar::__private::askama::Result<::std::string::String> {
                #[allow(unused_imports)]
                use ::askamastar::__private::askama::Template as _;
                match region {
                    #(#draws)*
                    _ => ::core::unreachable!("the page has {} regions", #count),
                }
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

/// The blocks of a template and of those it extends, read in that order.
#[derive(Default)]
struct Found {
    /// Those that are one element, of the blocks as they are drawn.
    elements: Vec<String>,
    seen: HashSet<String>,
    /// Those some template puts inside a drawing.
    drawn: HashSet<String>,
    /// Each block that is inside another, and the other.
    inside: Vec<(String, String)>,
}

impl Found {
    /// Every block in `nodes`, the ones inside others too. A block inside a condition or a loop is not looked for: what
    /// is around it decides whether it is on the page at all, so it is not a region of its own.
    fn read(&mut self, nodes: &[Box<Node<'_>>], within: Option<&str>, before: &mut String) {
        for node in nodes {
            let Node::BlockDef(block) = &**node else {
                before.push_str(&text(std::slice::from_ref(node), true));
                continue;
            };
            let name = *block.name;
            if let Some(within) = within {
                self.inside.push((name.to_owned(), within.to_owned()));
            }
            if in_drawing(before) {
                self.drawn.insert(name.to_owned());
            }
            if self.seen.insert(name.to_owned()) && is_element(&block.nodes) {
                self.elements.push(name.to_owned());
            }
            self.read(&block.nodes, Some(name), before);
        }
    }

    /// The blocks that can be sent alone. An element of an `<svg>` or a `<math>` sent by itself is read as HTML and
    /// draws nothing. The template that puts a block in a drawing may not be the one that puts another in the block.
    fn regions(mut self) -> Vec<String> {
        loop {
            let known = self.drawn.len();
            for (block, within) in &self.inside {
                if self.drawn.contains(within) {
                    self.drawn.insert(block.clone());
                }
            }
            if self.drawn.len() == known {
                break;
            }
        }
        self.elements.retain(|block| !self.drawn.contains(block));
        self.elements
    }
}

/// Whether what follows `html` is inside an `<svg>` or a `<math>`. One left open in either branch of a condition counts,
/// which costs a larger patch and loses nothing.
fn in_drawing(html: &str) -> bool {
    let html = html.to_ascii_lowercase();
    let mut open = 0_usize;
    for (at, _) in html.match_indices('<') {
        let tag = html[at + 1..].split('>').next().unwrap_or_default();
        let name = tag.split([' ', '/']).find(|part| !part.is_empty());
        if !matches!(name, Some("svg" | "math")) {
            continue;
        }
        if tag.starts_with('/') {
            open = open.saturating_sub(1);
        } else if !tag.ends_with('/') {
            open += 1;
        }
    }
    open > 0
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

    use super::Found;

    /// Of the first, which extends the second, and so on.
    fn regions_of(templates: &[&str]) -> Vec<String> {
        let mut found = Found::default();
        for template in templates {
            let ast = Ast::from_str(template, None, &Syntax::default()).unwrap();
            found.read(ast.nodes(), None, &mut String::new());
        }
        found.regions()
    }

    fn regions(template: &str) -> Vec<String> {
        regions_of(&[template])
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

    #[test]
    fn a_drawing_inside_a_drawing_does_not_end_it() {
        let block = r#"{% block it %}<g id="it"></g>{% endblock %}"#;
        for (before, is_region) in [
            (r#"<svg><svg class="icon"></svg>"#, false),
            (r#"<svg class="{{ a }}"/>"#, true),
            ("<SVG>", false),
            ("<svg></svg>", true),
        ] {
            assert_eq!(
                regions(&format!("{before}{block}")) == ["it"],
                is_region,
                "{before}"
            );
        }
    }

    #[test]
    fn a_block_of_a_drawing_another_template_has_is_part_of_it() {
        let child =
            r#"{% block chart %}{% block bars %}<g id="bars"></g>{% endblock %}{% endblock %}"#;
        let parent = "<svg>{% block chart %}{% endblock %}</svg>";
        assert_eq!(regions_of(&[child, parent]), Vec::<String>::new());
    }
}
