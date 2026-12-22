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

/// Everything after the address and the version, the same on every page. No address is written into an expression.
///
/// - `visit` reads an address in place. The visit before it is given up, so the last one asked for is the one shown.
/// - `follow` keeps the page's stream open, saying in `Last-Event-ID` which version the page has. Datastar opens it
///   again when it ends, with the version the last event brought.
/// - An answer that is a whole page brings its address in `data-at`, and the history and the stream go where it does.
///   The form it answers is cleared, as loading a page would clear it.
/// - An answer that is part of a page leaves it at no version `data-seen` can name. Datastar knows the version for the
///   stream it has open; one opened afresh asks for the whole page.
/// - A letter typed into a live form gives up the visit under way at once, so an answer never puts back what the field
///   held before it.
/// - A stream that has said nothing for 40 seconds, against a heartbeat every 15, is taken for lost.
const ATTRIBUTES: &str = concat!(
    r#" data-init="el.visit = (url, replace) => (el.visiting?.abort(), el.replace = replace,"#,
    r#" @get(url, {requestCancellation: el.visiting = new AbortController()}));"#,
    r#" el.follow = () => (el.following?.abort(), el.at = el.dataset.at, el.heard = Date.now(),"#,
    r#" 'live' in el.dataset && @get(el.at, {headers: {'last-event-id': el.dataset.seen}, retry: 'always',"#,
    r#" retryMaxCount: Infinity, requestCancellation: el.following = new AbortController()}));"#,
    r#" history.replaceState(history.state, '', el.dataset.at + location.hash); el.follow()""#,
    r#" data-on:click="(a => a && !evt.defaultPrevented"#,
    r#" && !(evt.button || evt.metaKey || evt.ctrlKey || evt.shiftKey || evt.altKey)"#,
    r#" && (evt.preventDefault(), el.visit(a.href)))(evt.target.closest('a[data-visit]'))""#,
    r#" data-on:submit="(f => f.matches('form[data-visit]') && (evt.preventDefault(),"#,
    r#" el.visit(f.getAttribute('action') + '?' + new URLSearchParams(new FormData(f, evt.submitter)))))(evt.target)""#,
    r#" data-on:input="evt.target.form?.dataset.visit == 'live' && el.visiting?.abort()""#,
    r#" data-on:input__debounce.200ms="(f => f?.dataset.visit == 'live'"#,
    r#" && el.visit(f.getAttribute('action') + '?' + new URLSearchParams(new FormData(f)), true))(evt.target.form)""#,
    r#" data-on:popstate__window="(at => at != el.dataset.at && el.visit(at, true))(location.pathname + location.search)""#,
    r#" data-on:datastar-fetch="evt.detail.type.startsWith('datastar-') && (el.heard = Date.now());"#,
    r#" evt.detail.type == 'datastar-patch-elements' && (!evt.detail.argsRaw.elements?.includes('</body>')"#,
    r#" ? el.dataset.seen = '' : (evt.detail.el.reset?.(), el.dataset.at && el.dataset.at != el.at"#,
    r#" && (el.dataset.at != location.pathname + location.search"#,
    r#" && (history[el.replace ? 'replaceState' : 'pushState'](null, '', el.dataset.at), el.replace || scrollTo(0, 0)),"#,
    r#" el.replace = false, el.follow())))""#,
    r#" data-on-interval__duration.10s="'live' in el.dataset && !document.hidden && Date.now() - el.heard > 40000"#,
    r#" && el.follow()""#,
);

/// The attributes of the layout's `<body>`: `<body{{ askamastar::body() }}>`. They load links and forms in place, keep
/// the address bar and the history on the page shown, and follow the page's changes.
///
/// Without them, or without scripts, the same page works by loading each address whole.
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
