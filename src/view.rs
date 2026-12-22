//! A page as it was drawn, and what turns one drawing into the next.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use askama_datastar::Html;

use crate::body::versioned;

/// What a page draws. [`view`](macro@crate::view) implements it.
pub trait View {
    /// The page, and its regions by themselves.
    ///
    /// # Errors
    ///
    /// The template's own.
    fn draw(&self) -> askama::Result<Drawn>;
}

/// A page as it was drawn, whole and by region.
#[derive(Clone, Debug)]
pub struct Drawn {
    whole: String,
    regions: Vec<String>,
}

/// A page and its regions, each as its template drew it.
#[must_use]
pub fn drawn(whole: String, regions: Vec<String>) -> Drawn {
    Drawn { whole, regions }
}

impl Drawn {
    /// Names what is drawn, the same for the same page. Two builds of a server may disagree, which costs a redraw.
    pub(crate) fn version(&self) -> String {
        let mut hasher = DefaultHasher::new();
        self.whole.hash(&mut hasher);
        format!("{:016x}", hasher.finish())
    }

    /// Whether a page showing `other` shows this already.
    pub(crate) fn is(&self, other: &Drawn) -> bool {
        self.whole == other.whole
    }

    pub(crate) fn page(&self) -> Html {
        versioned(&self.whole, &self.version())
    }

    /// What a page showing `before` is sent to show this.
    ///
    /// The regions that differ are swapped into the page as it was. If that makes the page as it is, they are all it
    /// needs; if not, something outside every region changed, and the whole page is sent. A region inside another is
    /// tried first, and the one around it is sent only when that was not all of its difference.
    pub(crate) fn since(&self, before: &Drawn) -> Html {
        let mut order: Vec<usize> = (0..self.regions.len()).collect();
        order.sort_by_key(|&i| self.regions[i].len());

        let mut page = before.whole.clone();
        let mut regions = before.regions.clone();
        let mut sent: Vec<&str> = Vec::new();
        for i in order {
            let (was, is) = (regions[i].clone(), self.regions[i].as_str());
            if was == is {
                continue;
            }
            if !page.contains(&was) {
                // A block of a template this one extends, in the place of which it draws something else.
                continue;
            }
            page = page.replacen(&was, is, 1);
            for region in &mut regions {
                *region = region.replacen(&was, is, 1);
            }
            sent.retain(|region| !is.contains(region));
            sent.push(is);
        }
        if page == self.whole {
            Html::trusted(sent.concat())
        } else {
            self.page()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Drawn, drawn};

    /// A list inside a section, and a count outside it.
    fn page(count: &str, heading: &str, list: &str, foot: &str) -> Drawn {
        let count = format!("<b id=\"count\">{count}</b>");
        let list = format!("<ul id=\"list\">{list}</ul>");
        let main = format!("<main id=\"main\"><h1>{heading}</h1>{list}</main>");
        drawn(
            format!("<body>{count}{main}<p>{foot}</p></body>"),
            vec![count, main, list],
        )
    }

    #[test]
    fn only_the_regions_that_differ_are_sent() {
        let sent = page("2", "h", "b", "f").since(&page("1", "h", "a", "f"));
        assert_eq!(sent.as_str(), "<b id=\"count\">2</b><ul id=\"list\">b</ul>");
    }

    #[test]
    fn the_region_around_another_is_sent_when_it_changed_too() {
        let sent = page("1", "new", "b", "f").since(&page("1", "h", "a", "f"));
        assert_eq!(
            sent.as_str(),
            "<main id=\"main\"><h1>new</h1><ul id=\"list\">b</ul></main>"
        );
    }

    #[test]
    fn a_change_outside_every_region_sends_the_page() {
        let now = page("1", "h", "b", "new");
        assert_eq!(now.since(&page("1", "h", "a", "f")), now.page());
    }

    #[test]
    fn a_region_that_reads_like_markup_before_it_sends_the_page() {
        let of = |text: &str| {
            let region = format!("<i id=\"a\">{text}</i>");
            drawn(format!("<i id=\"a\">1</i>{region}"), vec![region])
        };
        assert_eq!(of("2").since(&of("1")), of("2").page());
    }

    #[test]
    fn a_region_that_is_not_on_the_page_is_not_sent() {
        let of = |shown: &str, hidden: &str| {
            let shown = format!("<i id=\"a\">{shown}</i>");
            let hidden = format!("<i id=\"b\">{hidden}</i>");
            drawn(format!("<body>{shown}</body>"), vec![shown, hidden])
        };
        let sent = of("2", "2").since(&of("1", "1"));
        assert_eq!(sent.as_str(), "<i id=\"a\">2</i>");
        assert!(of("1", "2").is(&of("1", "1")));
    }
}
