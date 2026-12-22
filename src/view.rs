//! A page as it was drawn, and what turns one drawing into the next.

use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher as _;
use std::ops::Range;

use askama_datastar::{ElementPatchMode, Html, PatchElements};
use foldhash::fast::FixedState;

use crate::body::versioned;
use crate::parts::{Part, Parts, Same, is_blank};

/// What a page draws. [`view`](macro@crate::view) implements it.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a view",
    note = "a view is a struct under `#[askamastar::view(\"template.html\")]`"
)]
pub trait View {
    /// The whole page.
    ///
    /// # Errors
    ///
    /// The template's own.
    fn draw(&self) -> askama::Result<String>;
}

/// A page as it was drawn.
#[derive(Clone, Debug)]
pub struct Drawn {
    html: String,
    parts: Parts,
}

impl Drawn {
    pub fn new(html: String) -> Self {
        Self {
            parts: Parts::of(&html),
            html,
        }
    }

    /// The page as it is now, and what one showing this is sent to show it, in order. `None` if it does already.
    ///
    /// Both are compared from the outside in. Where the only difference between two elements is in the elements with an
    /// `id` inside them, those are what is sent; where there is any other, the element is, and in the end the page.
    /// So whatever is sent, the page it makes is this one, but for the space that is left where something was removed.
    ///
    /// The last event brings the version, so that a page that has only some of them is not taken for one that has all.
    pub fn next(&self, html: String) -> Option<(Self, Vec<PatchElements>)> {
        let same = same(self.html.as_bytes(), html.as_bytes())?;
        let now = Self {
            parts: self.parts.next(&self.html, &html, same),
            html,
        };
        let mut events = match changes(&Inside::page(self), &Inside::page(&now), same) {
            Some(changes) if size(&changes) < now.html.len() => now.events(self, &changes),
            _ => vec![whole(&now.html).patch()],
        };
        if let Some(last) = events.pop() {
            events.push(last.id(version(&now.html)));
        }
        Some((now, events))
    }

    fn events(&self, before: &Self, changes: &[Change]) -> Vec<PatchElements> {
        let (mut removed, mut added) = (Vec::new(), Vec::new());
        // By what the browser has to be reading for each to be an element: it drops a `<tr>` that comes after a `<p>`.
        let mut swapped: Vec<(&str, String)> = Vec::new();
        for change in changes {
            match change {
                Change::Removed(id) => removed.push(by_id(&before.html[id.clone()])),
                Change::Added(at, mode, id) => {
                    let added_here = Html::trusted(&self.html[at.clone()]).patch();
                    let id = by_id(&self.html[id.clone()]);
                    added.push(added_here.selector(id).mode(*mode));
                }
                Change::Changed(at) => {
                    let html = &self.html[at.clone()];
                    let inside = read_inside(html);
                    match swapped.iter_mut().find(|(other, _)| *other == inside) {
                        Some((_, together)) => together.push_str(html),
                        None => swapped.push((inside, html.to_owned())),
                    }
                }
            }
        }
        // One that moved from one list to another has left the first before it is put in the second.
        let mut events = Vec::new();
        if !removed.is_empty() {
            events.push(PatchElements::new_remove(removed.join(",")));
        }
        let swapped = swapped.into_iter();
        events.extend(swapped.map(|(_, html)| Html::trusted(html).patch()));
        events.extend(added);
        events
    }
}

/// What an element is only read inside of, if anything, by its name.
fn read_inside(html: &str) -> &'static str {
    let name = html[1..].split(|c: char| !c.is_ascii_alphanumeric());
    match &*name.take(1).collect::<String>().to_ascii_lowercase() {
        "td" | "th" => "tr",
        "tr" => "tbody",
        "tbody" | "thead" | "tfoot" | "caption" | "colgroup" => "table",
        "col" => "colgroup",
        _ => "",
    }
}

/// How much of two pages is the same. `None` if all of both is.
fn same(was: &[u8], is: &[u8]) -> Option<Same> {
    /// Compared this much at a time, which is many times faster than by the byte.
    const CHUNK: usize = 64;
    if was == is {
        return None;
    }
    let chunks = was.as_chunks::<CHUNK>().0.iter().zip(is.as_chunks().0);
    let mut before = chunks.take_while(|(a, b)| a == b).count() * CHUNK;
    let bytes = was[before..].iter().zip(&is[before..]);
    before += bytes.take_while(|(a, b)| a == b).count();

    let (was_left, is_left) = (&was[before..], &is[before..]);
    let chunks =
        (was_left.as_rchunks::<CHUNK>().1.iter().rev()).zip(is_left.as_rchunks().1.iter().rev());
    let mut after = chunks.take_while(|(a, b)| a == b).count() * CHUNK;
    let bytes = (was_left[..was_left.len() - after].iter().rev())
        .zip(is_left[..is_left.len() - after].iter().rev());
    after += bytes.take_while(|(a, b)| a == b).count();
    Some(Same {
        before,
        was_after: was.len() - after,
        is_after: is.len() - after,
    })
}

/// `html`, a page, with its version written in.
pub fn whole(html: &str) -> Html {
    versioned(html, &version(html))
}

/// Names a page, the same for the same page whichever process drew it.
pub fn version(html: &str) -> String {
    format!("{:016x}", FixedState::default().hash_one(html))
}

/// A selector for an `id` that needs no escaping.
fn by_id(id: &str) -> String {
    format!("[id=\"{id}\"]")
}

/// Something to be done to the page as it was.
enum Change {
    /// The element with this `id`, by where that is in the page as it was.
    Removed(Range<usize>),
    /// This is to be put before, after or inside the element with this `id`.
    Added(Range<usize>, ElementPatchMode, Range<usize>),
    /// This is to take the place of the element with its `id`.
    Changed(Range<usize>),
}

/// About as many bytes as it takes to say `changes`.
fn size(changes: &[Change]) -> usize {
    let size = |change: &Change| match change {
        Change::Removed(id) => id.len() + 8,
        Change::Added(at, _, id) => at.len() + id.len() + 120,
        Change::Changed(at) => at.len(),
    };
    changes.iter().map(size).sum()
}

/// What is inside an element, or the page.
struct Inside<'a> {
    page: &'a Drawn,
    at: Range<usize>,
    /// The element's `id`, unless this is the page.
    id: Option<&'a Range<usize>>,
    /// The parts directly inside.
    parts: Vec<&'a Part>,
    /// How many are inside those as well.
    all: usize,
}

impl<'a> Inside<'a> {
    fn page(page: &'a Drawn) -> Self {
        Self::new(page, 0..page.html.len(), None, 0..page.parts.all.len())
    }

    fn part(page: &'a Drawn, part: &'a Part) -> Self {
        let first = page
            .parts
            .all
            .partition_point(|p| p.at.start <= part.at.start);
        Self::new(page, part.inner.clone(), Some(&part.id), first..part.next)
    }

    fn new(
        page: &'a Drawn,
        at: Range<usize>,
        id: Option<&'a Range<usize>>,
        within: Range<usize>,
    ) -> Self {
        let all = within.len();
        let mut parts = Vec::new();
        let mut next = within.start;
        while next < within.end {
            parts.push(&page.parts.all[next]);
            next = page.parts.all[next].next;
        }
        Self {
            page,
            at,
            id,
            parts,
            all,
        }
    }

    fn id_of(&self, part: usize) -> Option<&'a str> {
        let part = self.parts.get(part)?;
        Some(&self.page.html[part.id.clone()])
    }

    fn ids(&self) -> HashSet<&'a str, FixedState> {
        (0..self.parts.len())
            .filter_map(|i| self.id_of(i))
            .collect()
    }

    /// The `id` to put a part inside of this by. `None` for a `<tr>` in a `<table>`, which a browser reading the page puts
    /// in a `<tbody>` nobody wrote.
    fn around(&self, part: usize) -> Option<Range<usize>> {
        let id = self.id?;
        let tag = &self.page.html[self.page.html[..id.start].rfind('<')?..];
        let is_table = tag.get(..6)?.eq_ignore_ascii_case("<table");
        let row = read_inside(&self.page.html[self.parts[part].at.clone()]) == "tbody";
        (!(is_table && row)).then(|| id.clone())
    }

    /// Where the space before a part starts: the end of the one before, or of the element's own tag.
    fn after(&self, part: usize) -> usize {
        part.checked_sub(1)
            .map_or(self.at.start, |before| self.parts[before].at.end)
    }

    /// Where the space before a part ends, which may be the one after the last.
    fn before(&self, part: usize) -> usize {
        self.parts.get(part).map_or(self.at.end, |p| p.at.start)
    }

    /// What is written before a part, since the one before it.
    fn between(&self, part: usize) -> &'a str {
        &self.page.html[self.after(part)..self.before(part)]
    }
}

/// What makes `was` into `is`. `None` if that takes more than changing the parts inside.
fn changes(was: &Inside<'_>, is: &Inside<'_>, same: Same) -> Option<Vec<Change>> {
    let mut changes = Vec::new();
    // Which are on both, once it matters.
    let mut ids = None;
    let (mut i, mut j) = (0, 0);
    loop {
        let (i_from, j_from) = (i, j);
        // To the next that is on both.
        while was.id_of(i) != is.id_of(j) {
            let (were, are) = ids.get_or_insert_with(|| (was.ids(), is.ids()));
            if was.id_of(i).is_some_and(|id| !are.contains(id)) {
                i += 1;
            } else if is.id_of(j).is_some_and(|id| !were.contains(id)) {
                j += 1;
            } else {
                // They are in another order.
                for id in moved((was, i), (is, j))? {
                    were.remove(id);
                    are.remove(id);
                }
            }
        }
        if (i, j) == (i_from, j_from) {
            if was.between(i) != is.between(j) {
                return None;
            }
        } else {
            let removed = was.parts[i_from..i].iter();
            changes.extend(removed.map(|part| Change::Removed(part.id.clone())));
            let mut left = Without::default();
            left.text.push_str(was.between(i_from));
            for part in i_from + 1..=i {
                left.seam();
                left.text.push_str(was.between(part));
            }
            if !left.is_drawn_as(&added(is, j_from..j, &mut changes)?) {
                return None;
            }
        }
        let (Some(old), Some(new)) = (was.parts.get(i), is.parts.get(j)) else {
            // A browser takes about 0.4 ms over an element changed or removed alone, and 0.01 ms over one in a list that
            // is as it was, so many are quicker in what they are in, though it is more to send.
            let many = changes.len() > 128 && changes.len() * 32 > is.all;
            return (!many).then_some(changes);
        };
        let (old_html, new_html) = (&was.page.html, &is.page.html);
        let untouched = old.at.end <= same.before || old.at.start >= same.was_after;
        if !untouched && old_html[old.at.clone()] != new_html[new.at.clone()] {
            let same_tag =
                old_html[old.at.start..old.inner.start] == new_html[new.at.start..new.inner.start];
            let inside = same_tag
                .then(|| (Inside::part(was.page, old), Inside::part(is.page, new)))
                .and_then(|(was, is)| self::changes(&was, &is, same));
            match inside {
                Some(inside) if size(&inside) < new.at.len() => changes.extend(inside),
                _ => changes.push(Change::Changed(new.at.clone())),
            }
        }
        i += 1;
        j += 1;
    }
}

/// The parts to take out of `was` and put back where they are in `is`, of those from here on that are on both: the fewest
/// that leave the others in order. `None` if that is more than one in sixteen, when the list is no slower for a browser
/// than they are. In the list they keep the focus as well, which one that is taken out loses.
fn moved<'a>(was: (&Inside<'a>, usize), is: (&Inside<'a>, usize)) -> Option<Vec<&'a str>> {
    let after = |(inside, from): (&Inside<'a>, usize)| {
        (from..inside.parts.len())
            .filter_map(|part| inside.id_of(part))
            .collect::<Vec<_>>()
    };
    let mut places: HashMap<&str, usize, FixedState> = HashMap::default();
    places.extend(after(was).into_iter().zip(0..));
    let on_both = |id| Some((id, *places.get(id)?));
    let both: Vec<_> = after(is).into_iter().filter_map(on_both).collect();

    // The longest that are in the order they were. Of those of each length that end so far, `ends` has the one that ends
    // soonest, and `before` the one before each.
    let mut ends: Vec<usize> = Vec::new();
    let mut before = Vec::with_capacity(both.len());
    for (i, &(_, place)) in both.iter().enumerate() {
        let longer = ends.partition_point(|&end| both[end].1 < place);
        before.push(longer.checked_sub(1).map(|shorter| ends[shorter]));
        match ends.get_mut(longer) {
            Some(end) => *end = i,
            None => ends.push(i),
        }
    }
    if (both.len() - ends.len()) * 16 > both.len() {
        return None;
    }
    let mut stays = vec![false; both.len()];
    let mut last = ends.last().copied();
    while let Some(i) = last {
        stays[i] = true;
        last = before[i];
    }
    let moved = both.iter().zip(stays).filter(|(_, stays)| !stays);
    Some(moved.map(|((id, _), _)| *id).collect())
}

/// The text around some parts that are not in it, and where they are not.
#[derive(Default)]
struct Without {
    text: String,
    seams: Vec<usize>,
}

impl Without {
    fn seam(&mut self) {
        self.seams.push(self.text.len());
    }

    /// The space at `at`, and whether a part was next to it.
    fn space(&self, at: usize) -> (&str, bool) {
        let rest = &self.text[at..];
        let space = &rest[..rest.len() - rest.trim_ascii_start().len()];
        let first = self.seams.partition_point(|&seam| seam < at);
        let seam = self.seams.get(first);
        (space, seam.is_some_and(|&seam| seam <= at + space.len()))
    }

    /// Whether this is drawn as `other` is. Where a part was, one space is as good as several, and not as none.
    /// Anywhere else it is what the page says, and may be in a `<pre>`.
    fn is_drawn_as(&self, other: &Self) -> bool {
        let (mut at, mut other_at) = (0, 0);
        loop {
            let ((space, seam), (other_space, other_seam)) =
                (self.space(at), other.space(other_at));
            let alike = (seam || other_seam) && !space.is_empty() && !other_space.is_empty();
            if space != other_space && !alike {
                return false;
            }
            at += space.len();
            other_at += other_space.len();
            let word = |text: &str| {
                text.find(|c: char| c.is_ascii_whitespace())
                    .unwrap_or(text.len())
            };
            let (rest, other_rest) = (&self.text[at..], &other.text[other_at..]);
            let (len, other_len) = (word(rest), word(other_rest));
            if rest[..len] != other_rest[..other_len] {
                return false;
            }
            if len == 0 {
                return true;
            }
            at += len;
            other_at += len;
        }
    }
}

/// How to put `parts` where they are, those with only space between them at once, and what is written around them that
/// does not come with them. `None` if there is nothing with an `id` beside them to put them by.
fn added(is: &Inside<'_>, parts: Range<usize>, changes: &mut Vec<Change>) -> Option<Without> {
    let mut written = Without::default();
    let mut from = parts.start;
    let mut start = is.after(from);
    while from < parts.end {
        let more = (from + 1..parts.end).take_while(|&part| is_blank(is.between(part)));
        let to = from + 1 + more.count();
        let (first, last) = (&is.parts[from].at, &is.parts[to - 1].at);
        if start == is.after(from) && is_blank(is.between(from)) {
            let at = start..last.end;
            changes.push(match from.checked_sub(1) {
                Some(before) => {
                    Change::Added(at, ElementPatchMode::After, is.parts[before].id.clone())
                }
                None => Change::Added(at, ElementPatchMode::Prepend, is.around(from)?),
            });
            start = last.end;
        } else if is_blank(is.between(to)) {
            let at = first.start..is.before(to);
            written.text.push_str(&is.page.html[start..first.start]);
            start = at.end;
            changes.push(match is.parts.get(to) {
                Some(after) => Change::Added(at, ElementPatchMode::Before, after.id.clone()),
                None => Change::Added(at, ElementPatchMode::Append, is.around(from)?),
            });
        } else {
            return None;
        }
        written.seam();
        from = to;
    }
    written
        .text
        .push_str(&is.page.html[start..is.before(parts.end)]);
    Some(written)
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::{Drawn, read_inside, version};
    use crate::parts::Parts;

    /// A browser: `html` after each event, by what Datastar does with it.
    fn apply(html: &str, event: &str) -> String {
        let line = |name: &str| {
            let of = event.lines().filter_map(|line| line.strip_prefix("data: "));
            let of: Vec<_> = of.filter_map(|line| line.strip_prefix(name)).collect();
            (!of.is_empty()).then(|| of.join("\n"))
        };
        let (mode, elements) = (line("mode "), line("elements ").unwrap_or_default());
        if elements.contains("</body>") {
            return elements;
        }
        let find = |html: &str, id: &str| {
            let all = Parts::of(html).all;
            let part = all.into_iter().find(|part| &html[part.id.clone()] == id);
            part.unwrap_or_else(|| panic!("no {id} in {html}"))
        };
        let mut html = html.to_owned();
        let ids = line("selector ").unwrap_or_default();
        let mut ids = ids
            .split(',')
            .map(|id| id.trim_start_matches("[id=\"").trim_end_matches("\"]"));
        match mode.as_deref() {
            Some("remove") => {
                for id in ids {
                    html.replace_range(find(&html, id).at, "");
                }
            }
            Some(mode) => {
                let part = find(&html, ids.next().unwrap());
                let at = match mode {
                    "before" => part.at.start,
                    "after" => part.at.end,
                    "prepend" => part.inner.start,
                    "append" => part.inner.end,
                    other => panic!("{other}"),
                };
                html.insert_str(at, &elements);
            }
            None => {
                let mut next = 0;
                let all = Parts::of(&elements).all;
                let first = read_inside(&elements);
                while let Some(part) = all.get(next) {
                    let inside = read_inside(&elements[part.at.clone()]);
                    assert_eq!(inside, first, "a browser drops it from {elements}");
                    let was = find(&html, &elements[part.id.clone()]).at;
                    html.replace_range(was, &elements[part.at.clone()]);
                    next = part.next;
                }
            }
        }
        html
    }

    /// The events that take a page from `was` to `is`, checked to do that.
    fn sent(was: &str, is: &str) -> Vec<String> {
        let (now, events) = Drawn::new(was.to_owned()).next(is.to_owned()).unwrap();
        assert_eq!(now.html, is);
        assert_eq!(now.parts, Parts::of(is), "read as if afresh, from {was}");
        let events: Vec<String> = events
            .iter()
            .map(|event| event.as_datastar_event().to_string())
            .collect();
        let shown = events
            .iter()
            .fold(was.to_owned(), |html, event| apply(&html, event));
        // Where something was removed, the space on both sides of it is left.
        let spaced = |html: &str| html.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(spaced(&shown), spaced(is), "from {was}\nby {events:#?}");
        // Not in one of these, where it shows.
        let kept = |html: &str| -> Vec<String> {
            let of = html.split("<pre>").skip(1);
            of.map(|of| of.split("</pre>").next().unwrap().to_owned())
                .collect()
        };
        assert_eq!(kept(&shown), kept(is), "from {was}\nby {events:#?}");
        let id = format!("id: {}", version(is));
        for (i, event) in events.iter().enumerate() {
            assert_eq!(
                event.contains(&id),
                i + 1 == events.len(),
                "only the last has it"
            );
        }
        events
    }

    /// Only what is said of the elements.
    fn said(was: &str, is: &str) -> Vec<String> {
        let events = sent(was, is).into_iter().map(|event| {
            let lines = event.lines().filter_map(|line| line.strip_prefix("data: "));
            let lines: Vec<_> = lines
                .map(|line| line.trim_start_matches("elements "))
                .collect();
            lines.join("|")
        });
        events.collect()
    }

    fn page(count: &str, rows: &[(u32, &str)]) -> String {
        let mut html = format!("<body><b id=\"count\">{count}</b><ul id=\"list\">");
        for (id, text) in rows {
            write!(html, "\n  <li id=\"r{id}\">{text}</li>").unwrap();
        }
        html + "\n</ul><p>foot, which is long enough that a page is more to send than a row is</p></body>"
    }

    #[test]
    fn what_changed_is_sent_and_nothing_around_it() {
        let was = page("1", &[(1, "a"), (2, "b"), (3, "c")]);
        let said = |count, rows: &[(u32, &str)]| said(&was, &page(count, rows));
        assert_eq!(
            said("2", &[(1, "a"), (2, "x"), (3, "c")]),
            ["<b id=\"count\">2</b><li id=\"r2\">x</li>"]
        );
        assert_eq!(
            said("1", &[(1, "a"), (3, "c")]),
            ["selector [id=\"r2\"]|mode remove"]
        );
    }

    #[test]
    fn what_was_added_is_put_where_it_goes() {
        let long = "a row that is longer than what is said of where to put another".repeat(3);
        let rows = |ids: &[u32]| page("1", &ids.iter().map(|id| (*id, &*long)).collect::<Vec<_>>());
        for (ids, whereabouts) in [
            (
                &[9, 1, 2, 3][..],
                &["selector [id=\"list\"]|mode prepend"][..],
            ),
            (&[1, 9, 2, 3], &["selector [id=\"r1\"]|mode after"]),
            (&[1, 2, 3, 8, 9], &["selector [id=\"r3\"]|mode after"]),
            (
                &[9, 1, 3],
                &[
                    "selector [id=\"r2\"]|mode remove",
                    "selector [id=\"list\"]|mode prepend",
                ],
            ),
        ] {
            let said = said(&rows(&[1, 2, 3]), &rows(ids));
            assert_eq!(said.len(), whereabouts.len());
            for (said, whereabouts) in said.iter().zip(whereabouts) {
                assert!(said.starts_with(whereabouts), "{said}");
            }
        }
    }

    #[test]
    fn a_change_outside_every_part_sends_what_is_around_it() {
        let was = page("1", &[(1, "a"), (2, "b")]);
        let is = was.replace("foot", "new");
        assert_eq!(said(&was, &is).len(), 1);
        assert!(said(&was, &is)[0].starts_with("<body>"));
        let is = was.replace("<ul id=\"list\">", "<ul id=\"list\" class=\"x\">");
        assert!(said(&was, &is)[0].starts_with("<ul id=\"list\" class=\"x\">"));
        let is = page("1", &[(2, "b"), (1, "a")]);
        assert!(
            said(&was, &is)[0].starts_with("<ul id=\"list\">"),
            "another order"
        );
    }

    #[test]
    fn a_row_that_changed_places_is_sent_and_not_its_list() {
        let rows = |ids: &[u32]| page("1", &ids.iter().map(|id| (*id, "a")).collect::<Vec<_>>());
        let ids: Vec<u32> = (0..40).collect();
        let to = |from: usize, to: usize| {
            let mut ids = ids.clone();
            let id = ids.remove(from);
            ids.insert(to, id);
            ids
        };
        for (from, place, whereabouts) in [
            (30, 0, "selector [id=\"list\"]|mode prepend"),
            (30, 10, "selector [id=\"r9\"]|mode after"),
            (3, 39, "selector [id=\"r39\"]|mode after"),
        ] {
            let said = said(&rows(&ids), &rows(&to(from, place)));
            let removed = format!("selector [id=\"r{from}\"]|mode remove");
            assert_eq!(said.len(), 2);
            assert_eq!(said[0], removed);
            assert!(said[1].starts_with(whereabouts), "{said:?}");
            let row = format!("<li id=\"r{from}\">a</li>");
            assert!(said[1].ends_with(&row), "{said:?}");
        }

        let mut two = to(30, 0);
        two.swap(20, 21);
        assert_eq!(said(&rows(&ids), &rows(&two)).len(), 3, "each is put back");
        // With one gone, one new and one that is written differently.
        let mut is = to(30, 0);
        is.remove(5);
        is.insert(12, 90);
        let is = rows(&is).replace("<li id=\"r20\">a", "<li id=\"r20\">b");
        assert_eq!(said(&rows(&ids), &is).len(), 4);
    }

    #[test]
    fn a_list_that_is_short_or_much_reordered_is_sent_whole() {
        let rows = |ids: Vec<u32>| page("1", &ids.iter().map(|id| (*id, "a")).collect::<Vec<_>>());
        let whole = |was: Vec<u32>, is: Vec<u32>| {
            assert!(said(&rows(was), &rows(is))[0].starts_with("<ul id=\"list\">"));
        };
        whole(vec![1, 2, 3, 4], vec![4, 1, 2, 3]);
        whole((0..40).collect(), (0..40).rev().collect());
    }

    #[test]
    fn many_rows_that_changed_are_sent_as_their_list() {
        let rows = |changed: u32| {
            let rows = (0..200).map(|id| (id, if id < changed { "new" } else { "old" }));
            page("1", &rows.collect::<Vec<_>>())
        };
        assert!(said(&rows(0), &rows(128))[0].starts_with("<li id=\"r0\">"));
        assert!(said(&rows(0), &rows(129))[0].starts_with("<ul id=\"list\">"));
        let all = page("1", &(0..200).map(|id| (id, "a")).collect::<Vec<_>>());
        let from = |id| page("1", &(id..200).map(|id| (id, "a")).collect::<Vec<_>>());
        assert!(said(&all, &from(128))[0].ends_with("mode remove"));
        assert!(said(&all, &from(129))[0].starts_with("<ul id=\"list\">"));
    }

    #[test]
    fn a_row_of_a_table_is_not_sent_after_what_is_not_one() {
        let page = |n: u32| {
            let foot = "long ".repeat(60);
            format!(
                "<body><b id=\"count\">{n}</b><table><caption id=\"c\">{n}</caption><tbody><tr id=\"r1\"><td>{n}</td></tr>\
                 <tr id=\"r2\"><td>{n}</td></tr><tr id=\"r3\"><td id=\"cell\">{n}</td></tr></tbody></table><p>{foot}</p></body>"
            )
        };
        assert_eq!(
            said(&page(1), &page(2)),
            [
                "<b id=\"count\">2</b>",
                "<caption id=\"c\">2</caption>",
                "<tr id=\"r1\"><td>2</td></tr><tr id=\"r2\"><td>2</td></tr>",
                "<td id=\"cell\">2</td>",
            ]
        );

        let foot = "long ".repeat(60);
        let table =
            |rows: &str| format!("<body><table id=\"t\">{rows}</table><p>{foot}</p></body>");
        let (one, two) = (
            "<tr id=\"r1\"></tr>",
            "<tr id=\"r2\"></tr><tr id=\"r1\"></tr>",
        );
        assert!(said(&table(one), &table(two))[0].starts_with("<table id=\"t\">"));
    }

    #[test]
    fn space_that_shows_is_not_taken_for_what_a_part_left() {
        let page = |pre: &str, after: &str| {
            let foot = "long ".repeat(60);
            format!(
                "<body><div id=\"all\"><i id=\"a\">a</i> <pre>{pre}</pre> {after}</div>{foot}</body>"
            )
        };
        let row = "<i id=\"b\">b</i> ";
        assert!(said(&page("a b", row), &page("a b", ""))[0].ends_with("mode remove"));
        assert!(said(&page("a b", row), &page("a\nb", ""))[0].starts_with("<div id=\"all\">"));
        assert!(said(&page("a b", ""), &page("a\nb", row))[0].starts_with("<div id=\"all\">"));
    }

    #[test]
    fn a_page_that_is_the_same_is_sent_nothing() {
        let was = page("1", &[(1, "a")]);
        assert!(Drawn::new(was.clone()).next(was).is_none());
    }

    #[test]
    fn a_part_that_moves_to_another_list_is_in_one_of_them() {
        let of = |a: &str, b: &str| {
            let foot = "long ".repeat(60);
            format!("<body><ul id=\"a\">{a}</ul><ul id=\"b\">{b}</ul><p>{foot}</p></body>")
        };
        let (x, y, z) = (
            "<li id=\"x\">1</li>",
            "<li id=\"y\">2</li>",
            "<li id=\"z\">3</li>",
        );
        sent(&of(&[x, y].concat(), z), &of(y, &[x, z].concat()));
        sent(
            &of(&[x, y].concat(), z),
            &of(&["new", y].concat(), &[z, x].concat()),
        );
        sent(&of(x, z), &of("none", &[x, z].concat()));
    }

    /// Pages that differ in every way at once, from numbers that are the same each time.
    #[test]
    fn whatever_changes_the_page_ends_as_it_is() {
        struct Numbers(u64);
        impl Numbers {
            fn below(&mut self, n: usize) -> usize {
                self.0 = self
                    .0
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1);
                usize::try_from(self.0 >> 33).unwrap() % n
            }
        }
        fn list(numbers: &mut Numbers, ids: &mut Vec<u32>, depth: u32) -> String {
            let mut html = String::new();
            for _ in 0..numbers.below(6) {
                match numbers.below(9) {
                    0 => html += "text",
                    8 => html += ["<pre>a b</pre>", "<pre>a\nb</pre>"][numbers.below(2)],
                    1 => html += "<br>",
                    2 => html += "<hr class=\"a\"> ",
                    _ if ids.is_empty() => {}
                    _ => {
                        // Near the first, so that most stay in order.
                        let id = ids.remove(numbers.below(3).min(ids.len() - 1));
                        let inside = if depth > 0 && numbers.below(2) == 0 {
                            list(numbers, ids, depth - 1)
                        } else {
                            numbers.below(3).to_string()
                        };
                        let tag = ["", " class=\"b\""][usize::from(numbers.below(9) == 0)];
                        write!(html, "\n<div id=\"e{id}\"{tag}>{inside}</div>").unwrap();
                    }
                }
            }
            html
        }
        let mut numbers = Numbers(7);
        let mut pages = (0..4000).map(|_| {
            let inside = list(&mut numbers, &mut (0..12).collect(), 2);
            let foot = "long ".repeat(200);
            format!("<body><div id=\"all\">{inside}</div><p>{foot}</p></body>")
        });
        let mut was = pages.next().unwrap();
        let mut whole = 0;
        for is in pages {
            if is != was {
                whole += usize::from(sent(&was, &is)[0].contains("</body>"));
            }
            was = is;
        }
        assert_eq!(whole, 0, "there is always an element around what changed");
    }

    /// Two lists of rows that change places, within one and between them, among others that come, go and change.
    #[test]
    fn whatever_changes_places_the_page_ends_as_it_is() {
        let mut number = 11_u64;
        let mut below = |n: usize| {
            number = number
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            usize::try_from(number >> 33).unwrap() % n
        };
        let draw = |lists: &[Vec<(usize, usize)>; 2]| {
            let list = |rows: &[(usize, usize)]| {
                let rows = rows.iter().map(|(id, text)| {
                    // Text of no element's own beside some, which cannot be put back with them.
                    let beside = if id % 40 == 0 { "beside" } else { "" };
                    format!("\n  <li id=\"r{id}\"><i id=\"i{id}\">{text}</i></li>{beside}")
                });
                rows.collect::<String>()
            };
            let [a, b] = lists.each_ref().map(|rows| list(rows));
            format!("<body><ul id=\"a\">{a}</ul><ul id=\"b\">{b}\n</ul></body>")
        };
        let mut lists = [
            (0..60).map(|id| (id, 0)).collect::<Vec<_>>(),
            (60..90).map(|id| (id, 0)).collect(),
        ];
        let mut new = 90;
        let (mut alone, mut changes) = (0, 0);
        let mut was = draw(&lists);
        for _ in 0..600 {
            for _ in 0..=below(3) {
                let (from, to) = (below(2), below(2));
                let at = below(lists[from].len());
                match below(8) {
                    0 => lists[from][at].1 += 1,
                    1 if lists[from].len() > 20 => {
                        lists[from].remove(at);
                    }
                    2 => {
                        lists[from].insert(at, (new, 0));
                        new += 1;
                    }
                    _ if lists[from].len() > 20 => {
                        let row = lists[from].remove(at);
                        let place = below(lists[to].len() + 1);
                        lists[to].insert(place, row);
                    }
                    _ => {}
                }
            }
            let is = draw(&lists);
            if is != was {
                changes += 1;
                let sent = sent(&was, &is);
                alone += usize::from(!sent.iter().any(|event| event.contains("<ul")));
            }
            was = is;
        }
        assert!(alone * 2 > changes, "{alone} of {changes} without a list");
    }
}
