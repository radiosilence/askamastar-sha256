//! The page being drawn, for what its templates write about it.
//!
//! A link says whether it leads to the page it is on, which may be any that shares the layout. Askama draws in one call
//! on one thread, so the page is kept beside that call for as long as it lasts, rather than handed through every
//! template.

use std::cell::RefCell;

/// The page being drawn.
#[derive(Clone)]
pub struct Here {
    pub address: String,
    /// Whether it has changes to follow.
    pub live: bool,
}

/// Where an address is from the page being drawn.
#[derive(Debug, PartialEq, Eq)]
pub enum Relation {
    Same,
    /// The page is at this path or under it, and searches for all that this does and more.
    Inside,
    Elsewhere,
}

thread_local! {
    static HERE: RefCell<Option<Here>> = const { RefCell::new(None) };
}

/// Runs `draw` with `here` as the page being drawn.
pub fn within<T>(here: Here, draw: impl FnOnce() -> T) -> T {
    /// Puts back what was there, a panic in a template included.
    struct Restore(Option<Here>);
    impl Drop for Restore {
        fn drop(&mut self) {
            HERE.set(self.0.take());
        }
    }
    let _restore = Restore(HERE.replace(Some(here)));
    draw()
}

pub fn here() -> Option<Here> {
    HERE.with_borrow(Clone::clone)
}

pub fn is_drawing() -> bool {
    HERE.with_borrow(Option::is_some)
}

pub fn relation(to: &str) -> Relation {
    HERE.with_borrow(|here| {
        here.as_ref()
            .map_or(Relation::Elsewhere, |here| from(&here.address, to))
    })
}

fn from(address: &str, to: &str) -> Relation {
    if to == address {
        return Relation::Same;
    }
    let (above, asked) = to.split_once('?').unwrap_or((to, ""));
    let (at, asks) = address.split_once('?').unwrap_or((address, ""));
    let under = |rest: &str| rest.is_empty() || (above != "/" && rest.starts_with('/'));
    let mut asked = asked.split('&').filter(|pair| !pair.is_empty());
    // Both were written by `Display`, so a pair that says the same thing is the same text.
    let asks: Vec<_> = asks.split('&').collect();
    if at.strip_prefix(above).is_some_and(under) && asked.all(|pair| asks.contains(&pair)) {
        Relation::Inside
    } else {
        Relation::Elsewhere
    }
}

#[cfg(test)]
mod tests {
    use super::{Here, Relation, relation, within};

    #[test]
    fn a_link_knows_where_the_page_is_from_it() {
        let from = |address: &str, to: &str| {
            let here = Here {
                address: address.into(),
                live: false,
            };
            within(here, || relation(to))
        };
        assert_eq!(from("/a?q=1", "/a?q=1"), Relation::Same);
        assert_eq!(from("/a?q=1", "/a"), Relation::Inside);
        assert_eq!(from("/a?q=1&page=2", "/a?q=1"), Relation::Inside);
        assert_eq!(from("/a/b", "/a"), Relation::Inside);
        assert_eq!(from("/a?page=2", "/a?page=3"), Relation::Elsewhere);
        assert_eq!(from("/a", "/a?page=2"), Relation::Elsewhere);
        assert_eq!(from("/ab", "/a"), Relation::Elsewhere);
        assert_eq!(from("/a", "/a/b"), Relation::Elsewhere);
        assert_eq!(from("/a", "/"), Relation::Elsewhere, "/ is above all");
        assert_eq!(relation("/a"), Relation::Elsewhere, "nothing is drawn");
    }
}
