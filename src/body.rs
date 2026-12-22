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
///   given up, so the last one asked for is the one shown, and the page being left is no longer followed. A visit that
///   brings no page, as when a login elsewhere or a file answers it, is left to the browser.
/// - `follow` keeps the page's stream open, saying in `Last-Event-ID` which version the page has. Datastar opens it
///   again when it ends, with the version the last event brought. It returns nothing, since what waits for a visit
///   would otherwise wait for the stream.
/// - `told` is whether the page's own stream shows what an action did, so that an answer leading to the page the person is
///   on needs no visit. Not when the stream is between tries, or has been quiet for longer than its heartbeat. Nor is it
///   asked when the page has to be read `afresh`: the answer set a cookie, which the stream was opened without, or was
///   a whole page.
/// - `send` posts a form for [`Action::form`](crate::Action::form), once however the connection fares, and then goes
///   where the `answer` says, unless the person has gone elsewhere since: followed a link, gone back, typed a search,
///   or been taken to another page by another form. A visit that only shows what another form did is not that. Datastar checks the form again, whatever
///   `formnovalidate` said to the browser, and never finishes with one it will not send; the browser has checked what
///   it should by the time a form submits, so it is told not to. It would also give up a form for another sent to the
///   same address, which may be another row's.
///
/// - `hold` has Datastar leave alone what is [kept](crate::keep()), which it does to an element that says so both on the
///   page and in what is sent. It would drop a patch to something inside as well, so the page says so only while one of
///   the page's own answers is acted on.
///
/// And the listeners, in order:
///
/// - Clicks and searches become visits. A letter typed into a live form gives up the visit under way at once, so an
///   answer never puts back what the field held before it; `typing` is that form until its search is sent, and a visit
///   anywhere else forgets it.
/// - Going back shows the page as it was left, `y` down it, which is kept in the history as the page scrolls. Going
///   back and forward again before the page came is staying.
/// - Before Datastar acts on an answer: what one to a form says is noted for `send`, a whole page being what a login in
///   front of the action answers with, which the page's own address leads to as well. Where an action posted by an
///   attribute of the application's own says to go, the page goes at once. A visit's page that is not one of
///   these is dropped, for the browser to load. What is kept is held if the answer is about the page it is on, or came
///   of typing.
/// - After it has: a whole page brings its address in `data-at`. If that is another, the history and the scroll go
///   there, and every form is as the server wrote it, not as the page before left the same element. One still waiting
///   for its answer gives its place to a copy, so that the answer is not taken for the copy's. Part of a page
///   leaves it at no version `data-seen` can name. Datastar knows the version for the stream it has open; one opened
///   afresh asks for the whole page.
/// - A stream that has said nothing for 40 seconds, against a heartbeat every 15, is taken for lost.
///
/// A form's fields hide its own properties of the same names, and a field may be called `dataset` or `reset`. So nothing
/// is read from a form by a name that a field in Rust could have.
const ATTRIBUTES: &str = concat!(
    r#" data-init="el.moves = 0; el.sent = new WeakMap(); el.here = () => location.pathname + location.search;"#,
    r#" el.reset = form => HTMLFormElement.prototype.reset.call(form);"#,
    r#" el.renew = form => (el.reset(form), form.ariaBusy = null, form.removeAttribute('data-failed'),"#,
    r#" el.sent.has(form) && form.replaceWith(form.cloneNode(true)));"#,
    r#" el.hold = on => el.querySelectorAll('[data-keep]').forEach(kept => kept.toggleAttribute('data-ignore-morph', on));"#,
    r#" el.hold(false);"#,
    r#" el.query = (form, by) => form.getAttribute('action') + '?' + new URLSearchParams(new FormData(form, by));"#,
    r#" el.keep = () => el.here() == el.dataset.at && history.replaceState({...history.state, y: scrollY}, '');"#,
    r#" el.visit = (url, by) => (el.visiting?.abort(), el.following?.abort(), el.visiting = new AbortController(),"#,
    r#" by == 'answer' || (el.typing = null), by && by != 'back' || el.moves++, el.by = by, el.shown = false, el.ariaBusy = true, by == 'back' || el.keep(),"#,
    r#" (visiting => @get(url, {retry: 'never', requestCancellation: visiting}).catch(() => {}).then(() =>"#,
    r#" visiting == el.visiting && (el.ariaBusy = null,"#,
    r#" el.shown || visiting.signal.aborted || by == 'typing' || location.assign(url), el.follow())))(el.visiting));"#,
    r#" el.follow = () => (el.following?.abort(), el.following = new AbortController(), el.at = el.dataset.at,"#,
    r#" el.heard = Date.now(), el.lost = false, 'live' in el.dataset && void @get(el.at, {headers: {'last-event-id': el.dataset.seen},"#,
    r#" retry: 'always', retryMaxCount: Infinity, requestCancellation: el.following}));"#,
    r#" el.leave = (to, afresh) => to.origin == location.origin ? !afresh && el.told(to) || el.visit(to.href, 'answer')"#,
    r#" : to.protocol == 'javascript:' || location.assign(to.href);"#,
    r#" el.told = to => to.href == new URL(el.dataset.at, location) && el.here() == el.dataset.at"#,
    r#" && 'live' in el.dataset && !el.ariaBusy && !el.lost && Date.now() - el.heard < 20000;"#,
    r#" el.send = (form, post) => form.ariaBusy == 'true' || ((sent, checks) => (el.visiting?.abort(),"#,
    r#" el.sent.set(form, sent), form.ariaBusy = true, form.removeAttribute('data-failed'),"#,
    r#" form.noValidate = true, post({contentType: 'form', retry: 'never', requestCancellation: 'disabled'})"#,
    r#".catch(() => sent.failed = true)"#,
    r#".then(() => sent.to && sent.moves == el.moves && el.leave(new URL(sent.to, sent.from), sent.afresh))"#,
    r#".then(() => el.sent.get(form) == sent && (el.sent.delete(form), form.ariaBusy = null,"#,
    r#" sent.failed ? form.setAttribute('data-failed', '') : sent.to && el.reset(form))),"#,
    r#" form.noValidate = checks))"#,
    r#"({moves: el.moves, from: new URL(form.getAttribute('action'), location)}, form.noValidate);"#,
    r#" history.replaceState(history.state, '', el.dataset.at + location.hash); el.follow()""#,
    r#" data-on:click="(a => a && !evt.defaultPrevented"#,
    r#" && !(evt.button || evt.metaKey || evt.ctrlKey || evt.shiftKey || evt.altKey)"#,
    r#" && (evt.preventDefault(), el.visit(a.href)))(evt.target.closest('a[data-visit]:not([target], [download])'))""#,
    r#" data-on:submit="evt.target.hasAttribute('data-visit') && !evt.target.hasAttribute('target')"#,
    r#" && (evt.preventDefault(), el.visit(el.query(evt.target, evt.submitter)))""#,
    r#" data-on:input="(form => form && (el.visiting?.abort(), el.moves++, el.typing = form))"#,
    r#"(evt.target.closest('form[data-visit=live]'))""#,
    r#" data-on:input__debounce.200ms="el.typing?.isConnected && el.visit(el.query(el.typing), 'typing')""#,
    r#" data-on:popstate__window="el.here() == el.dataset.at ? el.visiting?.abort()"#,
    r#" : (el.y = evt.state?.y, el.visit(el.here(), 'back'))""#,
    r#" data-on:scroll__window__debounce.200ms="el.keep()""#,
    r#" data-on:datastar-fetch__capture="(({type, argsRaw}, sent, page) => sent"#,
    r#" ? type == 'error' ? sent.failed = true : type == 'datastar-go' ? (sent.to = argsRaw.to, sent.afresh = argsRaw.afresh)"#,
    r#" : page && (sent.to = el.dataset.at, sent.afresh = true, evt.stopImmediatePropagation())"#,
    r#" : type == 'datastar-go' ? el.leave(new URL(argsRaw.to, location), argsRaw.afresh)"#,
    r#" : page && !argsRaw.elements.includes(' data-at=') ? evt.stopImmediatePropagation()"#,
    r#" : evt.detail.el == el && type == 'datastar-patch-elements' && (!page || el.by == 'typing' || argsRaw.elements"#,
    r#".includes(' data-at=' + JSON.stringify(el.dataset.at.replaceAll('&amp;', '&amp;' + '#38;')))) && el.hold(true))"#,
    r#"(evt.detail, el.sent.get(evt.detail.el), evt.detail.type == 'datastar-patch-elements'"#,
    r#" && evt.detail.argsRaw.elements?.includes('</body>'))""#,
    r#" data-on:datastar-fetch="(({type, el: from, argsRaw}) => (from == el && (type.startsWith('datastar-')"#,
    r#" ? (el.heard = Date.now(), el.lost = false) : type == 'retrying' && (el.lost = true)), type == 'datastar-patch-elements' && (el.hold(false), !argsRaw.elements?.includes('</body>')"#,
    r#" ? el.dataset.seen = '' : (el.shown = true, el.dataset.at == el.at ||"#,
    r#" (el.by == 'typing' || (el.moves++, el.typing = null, el.querySelectorAll('form').forEach(el.renew)),"#,
    r#" el.dataset.at == el.here() || (el.by == 'back' || el.by == 'typing'"#,
    r#" ? history.replaceState(history.state, '', el.dataset.at) : history.pushState(null, '', el.dataset.at)),"#,
    r#" el.by == 'typing' || scrollTo(0, el.by == 'back' && el.y || 0))))))(evt.detail)""#,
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
