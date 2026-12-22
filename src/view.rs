//! A page as it was drawn, and what turns one drawing into the next.

use std::cmp::Reverse;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::ops::Range;

use askama_datastar::Html;

use crate::body::versioned;

/// What a page draws. [`view`](macro@crate::view) implements it.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a view",
    note = "a view is a struct under `#[askamastar::view(\"template.html\")]`"
)]
pub trait View {
    /// How many regions the page has.
    #[doc(hidden)]
    const REGIONS: usize = 0;

    /// The whole page.
    ///
    /// # Errors
    ///
    /// The template's own.
    fn draw(&self) -> askama::Result<String>;

    /// One region by itself.
    #[doc(hidden)]
    fn region(&self, region: usize) -> askama::Result<String> {
        unreachable!(
            "the page has {} regions, and this is {region}",
            Self::REGIONS
        )
    }
}

/// A page as it was drawn, and where on it each region is.
#[derive(Clone, Debug)]
pub struct Drawn {
    whole: String,
    /// `None` is a region that is not on the page: a block of a template this one extends, in the place of which it
    /// draws something else.
    places: Vec<Option<Range<usize>>>,
}

impl Drawn {
    /// To be sent whole, and not followed.
    pub fn once(view: &impl View) -> askama::Result<Self> {
        Ok(Self {
            whole: view.draw()?,
            places: Vec::new(),
        })
    }

    /// To be followed by [`next`](Self::next).
    pub fn first<V: View>(view: &V) -> askama::Result<Self> {
        let whole = view.draw()?;
        let places = (0..V::REGIONS).map(|i| Ok(place(&whole, &view.region(i)?)));
        Ok(Self {
            places: places.collect::<askama::Result<_>>()?,
            whole,
        })
    }

    /// Names what is drawn, the same for the same page. Two builds of a server may disagree, which costs a redraw.
    pub fn version(&self) -> String {
        let mut hasher = DefaultHasher::new();
        self.whole.hash(&mut hasher);
        format!("{:016x}", hasher.finish())
    }

    pub fn page(&self) -> Html {
        versioned(&self.whole, &self.version())
    }

    /// The page as it is now, and what one showing this is sent to show it. `None` if that is nothing.
    ///
    /// The page is drawn whole, so no change is missed. A region is drawn by itself only to find where it is, and one
    /// that is all before or all after what changed is where it was.
    pub fn next(&self, view: &impl View) -> askama::Result<Option<(Self, Html)>> {
        let whole = view.draw()?;
        if whole == self.whole {
            return Ok(None);
        }
        let (was, is) = (self.whole.as_bytes(), whole.as_bytes());
        let before = same_start(was, is);
        let after = same_end(&was[before..], &is[before..]);
        let (was_after, is_after) = (was.len() - after, is.len() - after);
        let places = self.places.iter().enumerate();
        let places = places.map(|(i, place_was)| match place_was {
            Some(at) if at.end <= before => Ok(Some(at.clone())),
            Some(at) if at.start >= was_after => {
                let moved = |i: usize| i - was_after + is_after;
                Ok(Some(moved(at.start)..moved(at.end)))
            }
            _ => Ok(place(&whole, &view.region(i)?)),
        });
        let now = Self {
            places: places.collect::<askama::Result<_>>()?,
            whole,
        };
        let sent = now.since(self);
        Ok(Some((now, sent)))
    }

    fn since(&self, before: &Self) -> Html {
        let (was, is) = (before.whole.as_bytes(), self.whole.as_bytes());
        let places = before.places.iter().zip(&self.places);
        let mut changed: Vec<Change> = places
            .filter_map(|(was, is)| Some((was.clone()?, is.clone()?)))
            .filter(|(a, b)| was[a.clone()] != is[b.clone()])
            .collect();
        // One around another comes before it.
        changed.sort_by_key(|(at, _)| (at.start, Reverse(at.end)));
        match regions(was, is, &(0..was.len(), 0..is.len()), &changed) {
            Some(sent) => {
                let sent = sent.into_iter().map(|at| &self.whole[at]);
                Html::trusted(sent.collect::<String>())
            }
            None => self.page(),
        }
    }
}

/// Where something was, and where it is.
type Change = (Range<usize>, Range<usize>);

/// Which of the regions `inside` a part of the page make all of its difference when they are swapped, by where they are
/// now. `None` if they do not, because something around them changed too: then the part is sent.
fn regions(was: &[u8], is: &[u8], part: &Change, inside: &[Change]) -> Option<Vec<Range<usize>>> {
    let mut sent = Vec::new();
    let (mut a, mut b) = (part.0.start, part.1.start);
    let mut rest = inside;
    while let [region, others @ ..] = rest {
        let within = others.iter().take_while(|(at, _)| at.end <= region.0.end);
        let (within, next) = others.split_at(within.count());
        // No such range if they are not in the order they were.
        if was.get(a..region.0.start)? != is.get(b..region.1.start)? {
            return None;
        }
        match regions(was, is, region, within) {
            Some(regions) => sent.extend(regions),
            None => sent.push(region.1.clone()),
        }
        (a, b) = (region.0.end, region.1.end);
        rest = next;
    }
    (was.get(a..part.0.end)? == is.get(b..part.1.end)?).then_some(sent)
}

/// Where `region` is on the page. Its first characters are looked for, and the rest compared there: preparing to search
/// for a long text takes longer than drawing it.
fn place(page: &str, region: &str) -> Option<Range<usize>> {
    let start = &region[..region.floor_char_boundary(32)];
    let mut starts = page.match_indices(start).map(|(at, _)| at);
    let at = starts.find(|&at| page[at..].starts_with(region))?;
    Some(at..at + region.len())
}

/// Compared this much at a time, which is many times faster than by the byte.
const CHUNK: usize = 64;

fn same_start(a: &[u8], b: &[u8]) -> usize {
    let chunks = a.as_chunks::<CHUNK>().0.iter().zip(b.as_chunks().0);
    let same = chunks.take_while(|(a, b)| a == b).count() * CHUNK;
    let bytes = a[same..].iter().zip(&b[same..]);
    same + bytes.take_while(|(a, b)| a == b).count()
}

fn same_end(a: &[u8], b: &[u8]) -> usize {
    let (a_chunks, b_chunks) = (a.as_rchunks::<CHUNK>().1, b.as_rchunks().1);
    let chunks = a_chunks.iter().rev().zip(b_chunks.iter().rev());
    let same = chunks.take_while(|(a, b)| a == b).count() * CHUNK;
    let (a, b) = (&a[..a.len() - same], &b[..b.len() - same]);
    let bytes = a.iter().rev().zip(b.iter().rev());
    same + bytes.take_while(|(a, b)| a == b).count()
}

#[cfg(test)]
mod tests {
    use super::{Drawn, View};

    struct Page<const N: usize> {
        whole: String,
        regions: [String; N],
    }

    impl<const N: usize> View for Page<N> {
        const REGIONS: usize = N;

        fn draw(&self) -> askama::Result<String> {
            Ok(self.whole.clone())
        }

        fn region(&self, region: usize) -> askama::Result<String> {
            Ok(self.regions[region].clone())
        }
    }

    /// What a page showing the first is sent for each of the others in turn, `None` standing for the whole page.
    fn sent<const N: usize>(pages: &[Page<N>]) -> Vec<Option<String>> {
        let mut shown = Drawn::first(&pages[0]).unwrap();
        let mut all = Vec::new();
        for page in &pages[1..] {
            let (now, sent) = shown.next(page).unwrap().expect("it differs");
            all.push((sent != now.page()).then(|| sent.as_str().to_owned()));
            shown = now;
        }
        all
    }

    /// A list inside a section, and a count outside it.
    fn page(count: &str, heading: &str, list: &str, foot: &str) -> Page<3> {
        let count = format!("<b id=\"count\">{count}</b>");
        let list = format!("<ul id=\"list\">{list}</ul>");
        let main = format!("<main id=\"main\"><h1>{heading}</h1>{list}</main>");
        Page {
            whole: format!("<body>{count}{main}<p>{foot}</p></body>"),
            regions: [count, main, list],
        }
    }

    #[test]
    fn only_the_regions_that_differ_are_sent() {
        let long = "long ".repeat(50);
        let sent = sent(&[
            page("1", "h", "a", "f"),
            page("2", "h", "b", "f"),
            page("2", "h", &long, "f"),
            page("10", "h", &long, "f"),
            page("10", "h", "", "f"),
        ]);
        let list = |list: &str| Some(format!("<ul id=\"list\">{list}</ul>"));
        let count = |count: &str| format!("<b id=\"count\">{count}</b>");
        assert_eq!(sent[0], Some(count("2") + "<ul id=\"list\">b</ul>"));
        assert_eq!(sent[1], list(&long));
        assert_eq!(sent[2], Some(count("10")));
        assert_eq!(sent[3], list(""));
    }

    #[test]
    fn the_region_around_another_is_sent_when_it_changed_too() {
        let sent = sent(&[page("1", "h", "a", "f"), page("1", "new", "b", "f")]);
        let main = "<main id=\"main\"><h1>new</h1><ul id=\"list\">b</ul></main>";
        assert_eq!(sent, [Some(main.to_owned())]);
    }

    #[test]
    fn a_change_outside_every_region_sends_the_page() {
        let sent = sent(&[page("1", "h", "a", "f"), page("1", "h", "b", "new")]);
        assert_eq!(sent, [None]);
    }

    #[test]
    fn a_region_moved_by_a_change_before_it_is_where_it_would_be_found() {
        let after = page("100", "h", "a", "f");
        let shown = Drawn::first(&page("1", "h", "a", "f")).unwrap();
        let (now, _) = shown.next(&after).unwrap().unwrap();
        assert_eq!(now.places, Drawn::first(&after).unwrap().places);
    }

    #[test]
    fn a_page_that_is_the_same_is_sent_nothing() {
        let shown = Drawn::first(&page("1", "h", "a", "f")).unwrap();
        assert!(shown.next(&page("1", "h", "a", "f")).unwrap().is_none());
    }

    #[test]
    fn a_region_that_reads_like_markup_before_it_sends_the_page() {
        let of = |text: &str| {
            let region = format!("<i id=\"a\">{text}</i>");
            Page {
                whole: format!("<i id=\"a\">1</i>{region}"),
                regions: [region],
            }
        };
        assert_eq!(sent(&[of("1"), of("2")]), [None]);
    }

    #[test]
    fn regions_that_changed_places_send_the_page() {
        let of = |first: &str, second: &str| Page {
            whole: format!("<body>{first}{second}</body>"),
            regions: ["<i id=\"a\">1</i>".into(), "<i id=\"b\">2</i>".into()],
        };
        let (a, b) = ("<i id=\"a\">1</i>", "<i id=\"b\">2</i>");
        assert_eq!(sent(&[of(a, b), of(b, a)]), [None]);
    }

    #[test]
    fn a_region_that_is_not_on_the_page_is_not_sent() {
        let of = |shown: &str, hidden: &str| {
            let shown = format!("<i id=\"a\">{shown}</i>");
            let hidden = format!("<i id=\"b\">{hidden}</i>");
            Page {
                whole: format!("<body>{shown}</body>"),
                regions: [shown, hidden],
            }
        };
        let sent = sent(&[of("1", "1"), of("2", "2")]);
        assert_eq!(sent, [Some("<i id=\"a\">2</i>".to_owned())]);
        let shown = Drawn::first(&of("1", "1")).unwrap();
        assert!(shown.next(&of("1", "2")).unwrap().is_none());
    }
}
