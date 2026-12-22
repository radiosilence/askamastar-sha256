//! Where a form posts.

use std::fmt;

use askama_datastar::Html;

use crate::here::is_drawing;

/// Where an action is, as the `at` of a [`post`](macro@crate::post) gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    path: String,
}

impl Action {
    /// The attributes of the form that does it: `<form{{ Rename::at(id).form() }}>`.
    ///
    /// It has a `method` and an `action`, so it works before any script has loaded. Datastar posts it in place, once
    /// however the connection fares, and the page then goes where the answer redirects, on this site or another. If the
    /// person has followed a link by then, they stay where it leads.
    ///
    /// The form is `aria-busy` until it is answered, which stops a second press. It has `data-failed` after an answer
    /// that is an error, or none, until it is sent again. Both are there for a stylesheet to show.
    #[must_use]
    pub fn form(&self) -> Html {
        let path = &self.path;
        // The `<body>` sends it, and has nothing to send it with where a page is not being drawn.
        let in_place = if is_drawing() {
            concat!(
                r#" data-on:submit="document.body.send(el, how => @post(el.getAttribute('action'), how))""#,
                r#" data-preserve-attr="aria-busy data-failed""#,
            )
        } else {
            ""
        };
        Html::trusted(format!(r#" method="post" action="{path}"{in_place}"#))
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.path)
    }
}

/// The action at `path`, which is percent-encoded already.
#[must_use]
pub fn action(path: String) -> Action {
    Action { path }
}
