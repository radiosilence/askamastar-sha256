//! Finding the elements of a page that can be sent alone.
//!
//! Datastar finds what a patch is about by its `id`, so those are the elements that have one. They are read from the
//! page as it was drawn, not from its template, since a list's rows are only known then.
//!
//! This is not all of an HTML parser. It gives up on an element that it cannot be sure of, such as one whose end is left
//! to be implied, which is then sent as part of what is around it.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use foldhash::fast::FixedState;
use memchr::{memchr, memchr3, memmem};

/// An element with an `id`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// All of it, its tags included.
    pub at: Range<usize>,
    /// What is between its tags.
    pub inner: Range<usize>,
    pub id: Range<usize>,
    /// The part after this one and all those inside it.
    pub next: usize,
}

/// Elements that have no end tag.
const VOID: [&str; 13] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

/// Elements whose content is text, or is not in the document.
const TEXT: [&str; 6] = ["script", "style", "textarea", "title", "noscript", "iframe"];

/// Elements with nothing inside that can be sent alone. What is in a drawing is not HTML and would be read as if it were,
/// what is in a `<template>` is not in the document, and in a `<pre>` the space around an element shows.
const WHOLE: [&str; 4] = ["svg", "math", "template", "pre"];

/// Elements that are not found by their `id`, or do nothing when they are put there afresh.
const FIXED: [&str; 6] = ["html", "head", "body", "script", "style", "noscript"];

fn one_of(names: &[&str], name: &str) -> bool {
    names.iter().any(|of| of.eq_ignore_ascii_case(name))
}

struct Tag<'a> {
    name: &'a str,
    id: Option<Range<usize>>,
    /// Just after its `>`.
    end: usize,
    closed: bool,
}

/// The tag whose name starts at `start`.
fn tag(html: &str, start: usize) -> Option<Tag<'_>> {
    let bytes = html.as_bytes();
    let ends = |b: &u8| b.is_ascii_whitespace() || matches!(b, b'/' | b'>');
    let name = start..start + bytes[start..].iter().position(ends)?;
    let (mut at, mut from, mut id) = (name.end, name.end, None);
    loop {
        at += memchr3(b'>', b'"', b'\'', &bytes[at..])?;
        let quote = bytes[at];
        if quote == b'>' {
            return Some(Tag {
                name: &html[name],
                id,
                end: at + 1,
                closed: bytes[at - 1] == b'/',
            });
        }
        let before = bytes[from..at].trim_ascii_end();
        at += 1;
        // One anywhere else is part of a name or of a value without quotes.
        let Some(before) = before.strip_suffix(b"=") else {
            continue;
        };
        let value = at..at + memchr(quote, &bytes[at..])?;
        at = value.end + 1;
        from = at;
        let before = before.trim_ascii_end();
        let named = before.iter().rposition(u8::is_ascii_whitespace);
        let is_id = before[named.map_or(0, |space| space + 1)..].eq_ignore_ascii_case(b"id");
        if is_id && id.is_none() {
            id = Some(value);
        }
    }
}

/// Whether an `id` says the same in HTML, in a selector and in the document.
fn is_plain(id: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':');
    !id.is_empty() && id.bytes().all(plain)
}

/// An element whose end has not been found.
struct Open<'a> {
    name: &'a str,
    part: Option<usize>,
}

/// The elements of a page that can be sent alone, in the order they start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parts {
    pub all: Vec<Part>,
    /// Whether some element was left out for having an `id` that another has.
    doubled: bool,
}

/// What of two pages is the same: this much of the start, and what is after this in each.
#[derive(Clone, Copy, Debug)]
pub struct Same {
    pub before: usize,
    pub was_after: usize,
    pub is_after: usize,
}

impl Parts {
    pub fn of(html: &str) -> Self {
        let (mut all, _) = read(html, 0);
        let mut times: HashMap<&str, u32, FixedState> = HashMap::default();
        times.reserve(all.len());
        for part in &all {
            *times.entry(&html[part.id.clone()]).or_default() += 1;
        }
        let doubled = times.len() < all.len();
        all.retain(|part| part.at.end != usize::MAX && times[&html[part.id.clone()]] == 1);
        nest(&mut all);
        Self { all, doubled }
    }

    /// The parts of `is`, given that these are the parts of `was`. Only what is between the parts that are the same is
    /// read, so that a row is not looked for among ten thousand others.
    pub fn next(&self, was: &str, is: &str, same: Same) -> Self {
        self.reread(was, is, same).unwrap_or_else(|| Self::of(is))
    }

    /// `None` if what changed could not be read without what is around it.
    fn reread(&self, was: &str, is: &str, same: Same) -> Option<Self> {
        if self.doubled {
            return None;
        }
        let moved = |at: usize| at - same.was_after + same.is_after;
        // The innermost part that has all of the change inside it, and those directly inside that which have some.
        let (mut within, mut inner) = (0..self.all.len(), 0..was.len());
        let (from, to) = loop {
            let mut from = within.start;
            while from < within.end && self.all[from].at.end <= same.before {
                (inner.start, from) = (self.all[from].at.end, self.all[from].next);
            }
            let Some(part) = self.all[..within.end].get(from) else {
                break (from, from);
            };
            if part.inner.start <= same.before && same.was_after <= part.inner.end {
                let name = tag(was, part.at.start + 1)?.name;
                if one_of(&WHOLE, name) || one_of(&TEXT, name) {
                    return None;
                }
                (within, inner) = (from + 1..part.next, part.inner.clone());
                continue;
            }
            let mut to = from;
            while to < within.end && self.all[to].at.start < same.was_after {
                to = self.all[to].next;
            }
            if to < within.end {
                inner.end = self.all[to].at.start;
            }
            break (from, to);
        };
        let (read, closed) = read(&is[..moved(inner.end)], inner.start);
        if !closed {
            return None;
        }
        let gone = ids(was, &self.all[from..to]);
        let mut new = ids(is, &read);
        if new.len() < read.len() {
            return None;
        }
        new.retain(|id| !gone.contains(id));
        let (before, after) = (&self.all[..from], &self.all[to..]);
        if !new.is_empty()
            && (before.iter().chain(after)).any(|part| new.contains(&was[part.id.clone()]))
        {
            return None;
        }
        let before = before.iter().cloned().map(|mut part| {
            // One around the change ends after it.
            if part.at.end > inner.start {
                part.at.end = moved(part.at.end);
                part.inner.end = moved(part.inner.end);
            }
            part
        });
        let after = after.iter().map(|part| Part {
            at: moved(part.at.start)..moved(part.at.end),
            inner: moved(part.inner.start)..moved(part.inner.end),
            id: moved(part.id.start)..moved(part.id.end),
            next: 0,
        });
        let mut all = Vec::with_capacity(self.all.len() + read.len());
        all.extend(before);
        all.extend(read);
        all.extend(after);
        nest(&mut all);
        Some(Self {
            all,
            doubled: false,
        })
    }
}

/// The elements of `html` from `start` on that have an `id`, the end of one that has none being the largest number, and
/// whether every element that starts there ends there and no other does.
fn read(html: &str, start: usize) -> (Vec<Part>, bool) {
    let bytes = html.as_bytes();
    let mut parts: Vec<Part> = Vec::new();
    let mut open: Vec<Open<'_>> = Vec::new();
    let mut closed = true;
    // How many of those open are to be sent whole.
    let mut whole = 0_usize;
    let mut at = start;
    while let Some(found) = memchr(b'<', &bytes[at..]) {
        let start = at + found;
        at = start + 1;
        match bytes.get(at) {
            Some(b'!') if bytes[at..].starts_with(b"!--") => {
                let Some(end) = memmem::find(&bytes[at..], b"-->") else {
                    return (parts, false);
                };
                at += end + 3;
            }
            Some(b'/') => {
                let Some(end) = memchr(b'>', &bytes[at..]) else {
                    return (parts, false);
                };
                let name = html[at + 1..at + end].trim_ascii();
                at += end + 1;
                let opened = open
                    .iter()
                    .rposition(|open| open.name.eq_ignore_ascii_case(name));
                closed &= opened.is_some_and(|opened| opened + 1 == open.len());
                let Some(opened) = opened else {
                    continue;
                };
                for (i, open) in open.drain(opened..).enumerate() {
                    whole -= usize::from(one_of(&WHOLE, open.name));
                    if let (0, Some(part)) = (i, open.part) {
                        parts[part].inner.end = start;
                        parts[part].at.end = at;
                    }
                }
            }
            Some(b) if b.is_ascii_alphabetic() => {
                let Some(tag) = tag(html, at) else {
                    return (parts, false);
                };
                at = tag.end;
                let id = tag.id.filter(|id| {
                    whole == 0 && is_plain(&html[id.clone()]) && !one_of(&FIXED, tag.name)
                });
                let part = id.map(|id| {
                    parts.push(Part {
                        at: start..at,
                        inner: at..at,
                        id,
                        next: 0,
                    });
                    parts.len() - 1
                });
                let in_drawing = whole > 0 || one_of(&["svg", "math"], tag.name);
                if one_of(&VOID, tag.name) || (tag.closed && in_drawing) {
                    continue;
                }
                if let Some(part) = part {
                    // Until its end is found.
                    parts[part].at.end = usize::MAX;
                }
                if one_of(&TEXT, tag.name) {
                    at = text_end(html, at, tag.name);
                }
                whole += usize::from(one_of(&WHOLE, tag.name));
                open.push(Open {
                    name: tag.name,
                    part,
                });
            }
            _ => {}
        }
    }
    (parts, closed && open.is_empty())
}

/// Where the text of an element that holds only text ends.
fn text_end(html: &str, start: usize, name: &str) -> usize {
    let bytes = html.as_bytes();
    let mut at = start;
    while let Some(found) = memmem::find(&bytes[at..], b"</") {
        at += found;
        let rest = &bytes[at + 2..];
        if rest.len() >= name.len() && rest[..name.len()].eq_ignore_ascii_case(name.as_bytes()) {
            return at;
        }
        at += 2;
    }
    bytes.len()
}

/// What is between the tags of the element whose own starts at `start`. `None` if it has no end.
pub fn inside(html: &str, start: usize) -> Option<Range<usize>> {
    let bytes = html.as_bytes();
    let element = tag(html, start + 1)?;
    if one_of(&VOID, element.name) {
        return Some(element.end..element.end);
    }
    let after = |tag: &Tag<'_>| {
        if one_of(&TEXT, tag.name) {
            text_end(html, tag.end, tag.name)
        } else {
            tag.end
        }
    };
    let mut at = after(&element);
    // How many of its name are open.
    let mut open = 1;
    loop {
        let start = at + memchr(b'<', &bytes[at..])?;
        at = start + 1;
        match bytes.get(at)? {
            b'!' if bytes[at..].starts_with(b"!--") => {
                at += memmem::find(&bytes[at..], b"-->")? + 3;
            }
            b'/' => {
                let end = at + memchr(b'>', &bytes[at..])?;
                let name = html[at + 1..end].trim_ascii();
                open -= i32::from(name.eq_ignore_ascii_case(element.name));
                if open == 0 {
                    return Some(element.end..start);
                }
                at = end + 1;
            }
            b if b.is_ascii_alphabetic() => {
                let tag = tag(html, at)?;
                open += i32::from(tag.name.eq_ignore_ascii_case(element.name));
                at = after(&tag);
            }
            _ => {}
        }
    }
}

fn ids<'a>(html: &'a str, parts: &[Part]) -> HashSet<&'a str, FixedState> {
    parts.iter().map(|part| &html[part.id.clone()]).collect()
}

/// Works out which of `parts` are inside which.
fn nest(parts: &mut [Part]) {
    let mut around: Vec<usize> = Vec::new();
    for i in 0..parts.len() {
        while let Some(&last) = around.last() {
            if parts[last].at.end > parts[i].at.start {
                break;
            }
            parts[last].next = i;
            around.pop();
        }
        around.push(i);
    }
    let end = parts.len();
    for last in around {
        parts[last].next = end;
    }
}

/// Whether `text` is nothing but space.
pub fn is_blank(text: &str) -> bool {
    text.trim_ascii().is_empty()
}

#[cfg(test)]
mod tests {
    use super::{Part, Parts};

    /// Each part's `id`, and those of the ones directly inside it.
    fn tree(html: &str) -> String {
        fn list(html: &str, parts: &[Part], mut at: usize, end: usize) -> String {
            let mut out = Vec::new();
            while at < end {
                let part = &parts[at];
                assert!(
                    html[part.at.clone()].starts_with('<') && html[part.at.clone()].ends_with('>')
                );
                let inside = list(html, parts, at + 1, part.next);
                let inside = if inside.is_empty() {
                    inside
                } else {
                    format!("({inside})")
                };
                out.push(html[part.id.clone()].to_owned() + &inside);
                at = part.next;
            }
            out.join(" ")
        }
        let parts = Parts::of(html).all;
        list(html, &parts, 0, parts.len())
    }

    #[test]
    fn an_element_with_an_id_is_a_part() {
        for (html, expected) in [
            ("<ul id=\"a\"><li id='b'>1</li><li\n ID = \"c\">", "b"),
            (
                "<ul id=\"a\"><li id='b'>1</li><li\n id = \"c\"></li></ul>",
                "a(b c)",
            ),
            (
                "<div id=\"a\"><div><div id=\"b\"></div></div></div><p id=\"c\"></p>",
                "a(b) c",
            ),
            ("<DIV id=\"a\"></div>", "a"),
            (
                "<input id=\"a\"><input value=\"/\" id=\"b\"/><p id=\"c\"></p>",
                "a b c",
            ),
            ("<p data-id=\"a\" title=\" id='b'\">it's</p>", ""),
            (
                "<p data-on:click=\"a > b && '</p>'\" id=\"a\">1 < 2</p>",
                "a",
            ),
            ("<p title=it's id=\"a\"></p>", "a"),
            ("<title id=\"a\"><b id=\"b\"></b></title>", "a"),
        ] {
            assert_eq!(tree(html), expected, "{html}");
        }
    }

    /// Datastar would not find these, or would put back something else.
    #[test]
    fn what_cannot_be_sent_alone_is_not() {
        for (html, expected) in [
            ("<ul id=\"a\"><li id=\"b\">1<li id=\"c\">2</ul>", "a"),
            ("<div id=\"a\"><i id=\"b\"></i></div><i id=\"b\"></i>", "a"),
            (
                "<div id=\"a\"><svg id=\"b\"><g id=\"c\"/><g id=\"d\"></g></svg><i id=\"e\"></i></div>",
                "a(b e)",
            ),
            ("<svg/><i id=\"a\"></i>", "a"),
            ("<!-- <i id=\"a\"></i> --><i id=\"b\"></i>", "b"),
            (
                "<script id=\"a\">\"<i id='b'></i>\"</script><i id=\"c\"></i>",
                "c",
            ),
            ("<textarea id=\"a\"><i id=\"b\"></i></textarea>", "a"),
            ("<noscript><i id=\"a\"></i></noscript>", ""),
            ("<template id=\"a\"><i id=\"b\"></i></template>", "a"),
            (
                "<body id=\"a\"><i id=\"a&amp;b\"></i><i id=\"\"></i><i id=\"é\"></i></body>",
                "",
            ),
            ("<i id=\"a\"></i></b></div><i id=\"b\">", "a"),
            ("<i id=\"a", ""),
            ("<", ""),
        ] {
            assert_eq!(tree(html), expected, "{html}");
        }
    }
}
