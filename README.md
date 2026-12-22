# askamastar

A typed router for server-rendered applications on [axum](https://docs.rs/axum), [Askama](https://docs.rs/askama) and
[Datastar](https://data-star.dev).

A page's address is a struct. Its fields are the path's parameters and the search, so what a page shows is kept in one
place, the address, and handlers, links and forms are all checked against it when the application is compiled. The
server draws a page one way, and that drawing answers a browser loading the address, a link followed in place, and an
open page whose data has changed. The browser is sent HTML and Datastar, and no other script.

```toml
[dependencies]
askamastar = "0.1"
axum = "0.8"
serde = { version = "1", features = ["derive"] }
```

## Addresses

```rust
use askamastar::{Address, get};

#[get("/artists/{artist}")]
struct Albums {
    artist: String,
    q: String,
    #[default(1)]
    page: u32,
}

let albums = Albums::at("Burial");
assert_eq!(albums.to_string(), "/artists/Burial");
assert_eq!(albums.q("true love").page(2).to_string(), "/artists/Burial?q=true+love&page=2");
```

`at` takes the path's parameters, and each field of the search has a method giving the address with that field changed.
A field at its default is left out of the address. One that does not parse is its default, and the others stand; a path
parameter that does not parse is a 404.

In a template, `link` writes a link's attributes and `form` a search form's:

```html
<a{{ at.page(at.page + 1).link() }}>More</a>

<form{{ at.live_form() }}>
  <input type="search" name="{{ Albums::Q }}" value="{{ at.q }}">
</form>
```

`live_form` also searches as its fields change. A link has `aria-current` when it leads to the page it is on, or to one
that page is inside.

## Pages

A page is an address, what it loads, and the view it draws.

```rust,ignore
#[view("albums.html")]
struct AlbumsView {
    at: Albums,
    albums: Vec<Album>,
}

impl Page for Albums {
    type Cx = State<App>;
    type View = AlbumsView;

    async fn load(&self, app: &State<App>) -> axum::response::Result<AlbumsView> {
        let albums = app.albums(&self.artist, &self.q, self.page).await?;
        Ok(AlbumsView { at: self.clone(), albums })
    }

    fn changes(&self, app: &State<App>) -> Option<Changes> {
        Some(watch(app.changed.subscribe()))
    }
}
```

`Cx` is any axum extractor, so a page that needs somebody signed in takes the application's own. Pages share a layout by
Askama's `{% extends %}`. The layout loads Datastar in its `<head>` and turns the behaviour on at its `<body>`:

```html
<head>{{ askamastar::head() }}</head>
<body{{ askamastar::body() }}>{% block main %}{% endblock %}</body>
```

A page with `changes` is live. It is loaded again at each change, four times a second at most, and the open page is sent
what differs. The two drawings are compared as trees, on the server, by the elements that have an `id`:

```html
<ul id="albums">
  {% for album in albums %}<li id="album-{{ album.id }}">{{ album.title }}</li>{% endfor %}
</ul>
```

One album renamed sends that `<li>`, one added is put in its place, and one removed is taken out, however long the list.
A change to something with no `id` sends the nearest element around it that has one, or the page. Nothing says which
parts of a page depend on what, so there is nothing to keep in step with the template.

A page that was asleep or offline says which version it has when it reconnects, and is sent the current one if that has
moved on.

## Actions

```rust,ignore
#[post("/albums/{id}/rename")]
struct Rename {
    id: u32,
    title: String,
}

async fn rename(State(app): State<App>, Rename { id, title }: Rename) -> Result<Redirect> {
    app.rename(id, &title).await?;
    Ok(Album::at(id).redirect())
}
```

```html
<form{{ Rename::at(album.id).form() }}><input name="{{ Rename::TITLE }}" value="{{ album.title }}"></form>
```

The answer to an action is a redirect to the page that shows what it did, or off the site, as to somewhere that takes a
payment. A POST from another site is refused.

An action that several pages have a button for leaves the person on the one they were on, with whatever they had searched
for:

```rust,ignore
async fn star(State(app): State<App>, back: Back, Star { id }: Star) -> Redirect {
    app.star(id).await;
    back.or(&Albums::at("Burial"))
}
```

A form is `aria-busy` while it is being answered, and so is the `<body>` while a page is on its way, so a stylesheet can
show it:

```css
[aria-busy="true"] { opacity: 0.6 }
form[data-failed]::after { content: "That did not work. Try again." }
```

## The router

```rust,ignore
let app = Router::new()
    .page::<Albums>()
    .page::<Album>()
    .handle(rename)
    .datastar()
    .with_state(app);
```

`handle` reads the route off the handler's own arguments, so a path is written once. These are methods on axum's
`Router`, and any other route, layer or service goes beside them.

## Examples

- [`notes`](https://github.com/radiosilence/askamastar/blob/main/examples/notes.rs) is a whole application in one file:
  a searched and sorted list, a page for each note, and two actions.
- [`downloads`](https://github.com/radiosilence/askamastar/tree/main/examples/downloads) is a queue that moves by itself:
  progress on every page, questions answered from a list, a form that explains what is wrong with it, and a prompt before
  something is removed.
- [`board`](https://github.com/radiosilence/askamastar/tree/main/examples/board) is cards in columns, put in order by
  dragging or by buttons. Both send one action, a dropped card stays where it was put while the server is asked, and the
  whole of what a drag needs of the browser is in the attributes of one element.

```sh
cargo run --example downloads
```

## Editors

[askama-analyzer](https://github.com/radiosilence/askama-analyzer) reads `#[view]`, so a template has completion, hover,
definitions and renames for the view's fields and the methods of an address, and a mistake is marked where it is written
instead of on the struct. `askama-analyzer check` reports the same in CI.

## What it costs

`cargo bench` draws the list of the `downloads` example, with nine on it and two of them moving, beside the same
page wired to Datastar by hand. On one core of an M1 Pro:

| | sent | gzipped | server |
|---|--:|--:|--:|
| Load, by hand | 3.6 kB | 1.0 kB | 5 µs |
| Load | 8.9 kB | 2.7 kB | 13 µs |
| Update, by hand, all of `<main>` | 4.9 kB | 0.9 kB | 12 µs |
| Update, by hand, only the section that can change | 1.1 kB | 0.3 kB | 4 µs |
| Update | 1.2 kB | 0.4 kB | 16 µs |

And a change to a list of ten thousand rows, 2.7 MB of page:

| | sent | server |
|---|--:|--:|
| One row changed, by hand, the list | 2.7 MB | 2.5 ms |
| One row changed, by hand, the row | 0.3 kB | under 0.01 ms |
| One row changed | 0.4 kB | 5.4 ms |
| A row added, by hand, the list | 2.7 MB | 2.5 ms |
| A row added | 0.5 kB | 5.9 ms |

In Chrome, one of those rows is changed 16 ms after the click that asked for it, and one is added in 22 ms, most of it
the browser laying ten thousand rows out again. A thousand changed at once are sent as the list and take 170 ms.

An update is about the size of the smallest that could be written by hand, without anybody working out what a change
touches. It costs the server more to find, because the whole page is drawn to be sure that nothing else on it moved: of
the 5.4 ms, 4 are drawing ten thousand rows. The markup a load has over the page by hand is the `<body>`'s attributes,
the same on every page. An action that leads to another page takes two requests, its own and one for that page. One
that leads to the live page it is on takes one, and the page's stream shows what it did.

## Without scripts

Links are links and forms are forms, so an application works before Datastar has loaded, and without it. A live form
needs a button to be sent by, which can go in a `<noscript>`.

## Limits

- Addresses are written from the root of the site, so these routes cannot be nested under a prefix.
- A search form's address holds what its fields say. Any other part of the search that should be kept is an
  `<input type="hidden">`.
- An action that answers with an error leaves the page as it is, and marks its form with `data-failed`. A form with
  mistakes worth explaining redirects to a page that explains them, with what was typed in its address.
- An action leads off the site with a 303, as `Redirect::to` answers. A 307 or a 308 posts the form again, which a script
  cannot do to another site.
- What somebody has opened on the page, such as a `<details>`, is not in its address, so an update closes it unless the
  element has `data-preserve-attr="open"`.
- A path parameter is one whole segment, and there is no `{*rest}`.
- Templates are read from `templates/`, and `askama.toml` is not.
- Datastar evaluates its attributes, so a Content Security Policy needs `'unsafe-eval'`. `askama_datastar::Csp` writes
  one.
- `None` and an empty list are written as nothing, so an `Option` or a `Vec` in a search cannot have another default.
- A search has no field called `link`, `form`, `live_form` or `redirect`, which are methods of every address.
- What is inside an `<svg>`, a `<math>`, a `<pre>` or a `<template>` is not sent alone, and neither is an element whose
  end tag is left out or whose `id` is anything but ASCII letters, digits and `-_.:`. What is around it is.
- A list is sent whole when more than one in sixteen of its items change places. Otherwise each of those is taken out and
  put back, which loses the focus if it was in one, as moving to another list does.
- `Cx` is read when a page opens, and again when an action's answer sets a cookie. What else can change while the page is
  open, such as a session kept on the server, is read in `load`.
- A server keeps the last drawing of each open page that has `changes`, so ten thousand rows are about 3 MB a viewer.
- Behind a proxy, `Host` has to be passed on unchanged: where a browser does not send `Sec-Fetch-Site`, as on plain HTTP,
  it is what a POST's `Origin` is compared with.
- Uploads are not read: a handler for `multipart/form-data` is an ordinary axum route.

## Related crates

[`askama_datastar`](https://docs.rs/askama_datastar) is the layer below, for an application that wants Datastar's events
and streams with a structure of its own. `axum-extra`'s `TypedPath` types the path alone, for any axum application.

## Licence

MIT or Apache-2.0, at your option.
