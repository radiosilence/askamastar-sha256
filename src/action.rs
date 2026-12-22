//! Where a form posts.

use std::fmt;

use askama_datastar::Html;

/// Where an action is, as the `at` of a [`post`](macro@crate::post) gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    path: String,
}

impl Action {
    /// The attributes of the form that does it: `<form{{ Rename::at(id).form() }}>`.
    ///
    /// It has a `method` and an `action`, so it works before any script has loaded. Datastar posts it in place, and it
    /// is `aria-busy` until it is answered, which stops a second press and gives a stylesheet something to draw.
    #[must_use]
    pub fn form(&self) -> Html {
        Html::trusted(format!(
            concat!(
                r#" method="post" action="{}""#,
                r#" data-on:submit="el.ariaBusy == 'true' || @post(el.getAttribute('action'), {{contentType: 'form'}})""#,
                r#" data-on:datastar-fetch="evt.detail.el == el && (el.ariaBusy = evt.detail.type != 'finished')""#,
            ),
            self.path
        ))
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
