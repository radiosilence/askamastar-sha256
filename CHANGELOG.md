# Changelog

## 0.1.0

### Added

- **A page's address is a struct.** `#[get]` makes a struct the address of a page: its fields are the path's parameters and the search, axum reads it as an extractor, and it writes its own links and search forms, leaving out what is at its default.
- **A page is drawn one way.** `Page` loads and draws what is at an address, and that answers a browser, a link followed in place and an open page whose data has changed. The two drawings are compared by the elements that have an `id`, so an open page is sent the row that changed, was added or was removed, and not the list.
- **A form posts to a struct.** `#[post]` makes a struct what a form says and where it goes. It works without scripts, Datastar posts it in place, and the page goes where the answer redirects, on the site or off it. `Back` leads to the page the form was sent from. A POST from another site is refused.
- **Routes are read off their handlers.** `RouterExt` puts pages and handlers on axum's `Router` with the path taken from the type, so it is written once.

### Internal

- **Benchmarks against the same pages wired by hand.** `cargo bench` measures what a load, a live update and an action send and cost beside plain Datastar, on an ordinary page and on one of ten thousand rows.
