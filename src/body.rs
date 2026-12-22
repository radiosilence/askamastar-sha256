//! What the browser is given: attributes, and Datastar to read them. There is no other script.

use askama_datastar::{Html, script};

use crate::here::here;

/// Where [`RouterExt::datastar`](crate::RouterExt::datastar) serves Datastar.
pub const SCRIPT: &str = "/datastar.js";

/// Datastar's script tag, for the layout's `<head>`: `{{ askamastar::head() }}`.
///
/// A page keeps the script it loaded when it is redrawn, since a second one would be a second Datastar.
#[must_use]
pub fn head() -> Html {
    let url = script::url(SCRIPT);
    Html::trusted(format!(
        r#"<script type="module" src="{url}" data-ignore-morph></script>"#
    ))
}

/// The version of the page, filled in once it is drawn. Askama escapes `"` in text, so this is found only where
/// [`body`] put it.
const SEEN: &str = "data-seen=\"\"";

/// Everything after the address and the version, the same on every page. A page shown in place should be no worse than
/// the same page loaded, which is what most of this is for. No address is written into an expression.
///
/// `data-init` gives the element its functions:
///
/// - `visit` reads an address in place, after a click, going `back` in the history, or `typing`. The visit before it is
///   given up, so the last one asked for is the one shown. One that brings no page, as when a login elsewhere or a file
///   answers it, is left to the browser.
/// - `follow` keeps the page's stream open, saying in `Last-Event-ID` which version the page has. Datastar opens it
///   again when it ends, with the version the last event brought.
/// - `send` posts a form for [`Action::form`](crate::Action::form), once however the connection fares. Datastar checks
///   the form again, whatever `formnovalidate` said to the browser, and never finishes with one it will not send; the
///   browser has checked what it should by the time a form submits, so it is told not to.
///
/// And the listeners, in order:
///
/// - Clicks and searches become visits. A letter typed into a live form gives up the visit under way at once, so an
///   answer never puts back what the field held before it; `typing` is that form until its search is sent, and a visit
///   anywhere else forgets it.
/// - Going back shows the page as it was left, `y` down it, which is kept in the history as the page scrolls.
/// - Before Datastar acts on an answer: one to a form sent before the last visit is dropped, since the person has gone
///   elsewhere and what the form did is done; and so is a page that is not one of these.
/// - After it has: a whole page brings its address in `data-at`, and the history, the scroll and the stream go where it
///   does, with every form as the server wrote it. Part of a page leaves it at no version `data-seen` can name. Datastar
///   knows the version for the stream it has open; one opened afresh asks for the whole page.
/// - A stream that has said nothing for 40 seconds, against a heartbeat every 15, is taken for lost.
///
/// A form's fields hide its own properties of the same names, and a field may be called `dataset` or `reset`. So nothing
/// is read from a form by a name that a field in Rust could have.
const ATTRIBUTES: &str = concat!(
    r#" data-init="el.moves = 0; el.sent = new WeakMap();"#,
    r#" el.reset = form => HTMLFormElement.prototype.reset.call(form);"#,
    r#" el.query = (form, by) => form.getAttribute('action') + '?' + new URLSearchParams(new FormData(form, by));"#,
    r#" el.keep = () => history.replaceState({...history.state, y: scrollY}, '');"#,
    r#" el.visit = (url, by) => (el.visiting?.abort(), el.visiting = new AbortController(), el.typing = null,"#,
    r#" el.moves++, el.by = by, el.shown = false, el.ariaBusy = true, by == 'back' || el.keep(),"#,
    r#" (visiting => @get(url, {retry: 'never', requestCancellation: visiting}).catch(() => {}).then(() =>"#,
    r#" visiting == el.visiting && (el.ariaBusy = null,"#,
    r#" el.shown || visiting.signal.aborted || by == 'typing' || location.assign(url))))(el.visiting));"#,
    r#" el.follow = () => (el.following?.abort(), el.following = new AbortController(), el.at = el.dataset.at,"#,
    r#" el.heard = Date.now(), 'live' in el.dataset && @get(el.at, {headers: {'last-event-id': el.dataset.seen},"#,
    r#" retry: 'always', retryMaxCount: Infinity, requestCancellation: el.following}));"#,
    r#" el.send = (form, post) => form.ariaBusy == 'true' || ((sent, checks) => (el.visiting?.abort(),"#,
    r#" el.typing = null, el.sent.set(form, sent), form.ariaBusy = true, form.removeAttribute('data-failed'),"#,
    r#" form.noValidate = true, post({contentType: 'form', retry: 'never'}).catch(() => sent.failed = true).then(() =>"#,
    r#" (form.ariaBusy = null, form.toggleAttribute('data-failed', sent.failed))),"#,
    r#" form.noValidate = checks))({moves: el.moves, failed: false}, form.noValidate);"#,
    r#" history.replaceState(history.state, '', el.dataset.at + location.hash); el.follow()""#,
    r#" data-on:click="(a => a && !evt.defaultPrevented"#,
    r#" && !(evt.button || evt.metaKey || evt.ctrlKey || evt.shiftKey || evt.altKey)"#,
    r#" && (evt.preventDefault(), el.visit(a.href)))(evt.target.closest('a[data-visit]:not([target], [download])'))""#,
    r#" data-on:submit="evt.target.hasAttribute('data-visit') && !evt.target.hasAttribute('target')"#,
    r#" && (evt.preventDefault(), el.visit(el.query(evt.target, evt.submitter)))""#,
    r#" data-on:input="(form => form && (el.visiting?.abort(), el.typing = form))"#,
    r#"(evt.target.closest('form[data-visit=live]'))""#,
    r#" data-on:input__debounce.200ms="el.typing?.isConnected && el.visit(el.query(el.typing), 'typing')""#,
    r#" data-on:popstate__window="(at => at != el.dataset.at && (el.y = evt.state?.y, el.visit(at, 'back')))"#,
    r#"(location.pathname + location.search)""#,
    r#" data-on:scroll__window__debounce.200ms="el.keep()""#,
    r#" data-on:datastar-fetch__capture="(({type, el: from, argsRaw}, sent) =>"#,
    r#" type == 'error' ? sent && (sent.failed = true) : type == 'datastar-patch-elements' && (sent"#,
    r#" ? sent.moves < el.moves && (el.reset(from), evt.stopImmediatePropagation())"#,
    r#" : from == el && argsRaw.elements?.includes('</body>') && !argsRaw.elements.includes(' data-at=')"#,
    r#" && evt.stopImmediatePropagation()))(evt.detail, el.sent.get(evt.detail.el))""#,
    r#" data-on:datastar-fetch="(({type, el: from, argsRaw}, by) => (type.startsWith('datastar-') && from == el"#,
    r#" && (el.heard = Date.now()), type == 'datastar-patch-elements' && (!argsRaw.elements?.includes('</body>')"#,
    r#" ? el.dataset.seen = '' : (el.shown = true, !el.dataset.at || el.dataset.at == el.at"#,
    r#" ? el.sent.has(from) && el.reset(from) : (by == 'typing' || el.querySelectorAll('form').forEach(el.reset),"#,
    r#" el.dataset.at == location.pathname + location.search || (by"#,
    r#" ? history.replaceState(history.state, '', el.dataset.at) : history.pushState(null, '', el.dataset.at)),"#,
    r#" by == 'typing' || scrollTo(0, by == 'back' && el.y || 0), el.follow())))))"#,
    r#"(evt.detail, evt.detail.el == el && el.by)""#,
    r#" data-on-interval__duration.10s="'live' in el.dataset && !document.hidden && Date.now() - el.heard > 40000"#,
    r#" && el.follow()""#,
);

/// The attributes of the layout's `<body>`: `<body{{ askamastar::body() }}>`. They load links and forms in place, keep
/// the address bar and the history on the page shown, and follow the page's changes. A layout that has [`head`] needs
/// them, since the forms of its actions are sent by the `<body>`.
///
/// While a page is on its way, the `<body>` is `aria-busy`.
///
/// Without scripts, the same page works by loading each address whole.
#[must_use]
pub fn body() -> Html {
    let Some(here) = here() else {
        // Drawn by something other than its route, such as a test of the template.
        return Html::new();
    };
    let at = here.address.replace('&', "&#38;");
    let live = if here.live { " data-live" } else { "" };
    Html::trusted(format!(r#" data-at="{at}" {SEEN}{live}{ATTRIBUTES}"#))
}

/// `page` with its version written in.
pub fn versioned(page: &str, version: &str) -> Html {
    Html::trusted(page.replacen(SEEN, &format!("data-seen=\"{version}\""), 1))
}
