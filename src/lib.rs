//! Compile Askama button bindings and Axum routes together.
//!
//! An unknown action fails to compile when Askama checks the template.
//!
//! ```compile_fail,E0609
//! use askama::Template;
//! use askamastar::actions;
//! async fn increment() {}
//! actions! { Actions(()) { increment => "/increment" } }
//! #[derive(Template)]
//! #[template(ext = "html", source = r#"<button data-askamastar="{{ actions.reset }}">Reset</button>"#)]
//! struct Page { actions: Actions }
//! ```

#[doc(hidden)]
pub use {askama_datastar, axum};

#[doc(hidden)]
pub const fn check_path(path: &str) {
    let bytes = path.as_bytes();
    assert!(
        bytes.len() > 1 && bytes[0] == b'/',
        "expected an absolute action path"
    );
    let mut i = 1;
    while i < bytes.len() {
        let c = bytes[i];
        assert!(
            c.is_ascii_alphanumeric()
                || matches!(c, b'_' | b'-')
                || (c == b'/' && bytes[i - 1] != b'/'),
            "expected a static local action path"
        );
        i += 1;
    }
}

/// Declare a page's POST handlers and their static paths.
///
/// The type in parentheses is the Axum router state. Mount the router at
/// the root and load the returned script URL as an ES module.
///
/// ```
/// use askamastar::actions;
/// async fn increment() {}
/// actions! { Actions(()) { increment => "/increment" } }
/// let app = Actions::router();
/// assert_eq!(Actions::ALL.increment, "increment");
/// ```
///
/// ```compile_fail
/// use askamastar::actions;
/// async fn increment() {}
/// actions! { Actions(()) { increment => "//other.example" } }
/// ```
#[macro_export]
macro_rules! actions {
    ($vis:vis $name:ident ($state:ty) { $($handler:ident => $path:literal),+ $(,)? }) => {
        $(const _: () = $crate::check_path($path);)+

        $vis struct $name {
            $(pub $handler: &'static str,)+
        }

        impl $name {
            /// Pass this value to the template as its action bindings.
            pub const ALL: Self = Self { $($handler: stringify!($handler),)+ };

            fn asset() -> &'static $crate::askama_datastar::Asset {
                static JS: $crate::askama_datastar::Asset = $crate::askama_datastar::Asset::new(
                    concat!(
                        "import { actions, attribute } from '/askamastar/datastar.js';\n",
                        "const routes = new Map([\n",
                        $("  ['", stringify!($handler), "', '", $path, "'],\n",)+
                        "]);\n",
                        r#"
attribute({
  name: 'askamastar',
  requirement: { key: 'denied', value: 'must' },
  apply({ el, value, error }) {
    const path = routes.get(value);
    if (!path || !(el instanceof HTMLButtonElement)) return;
    let pending = false;
    async function post(evt) {
      evt.preventDefault();
      if (pending || el.disabled) return;
      pending = el.disabled = true;
      try {
        await actions.post({ el, evt, error, cleanups: new Map() }, path, {
          requestCancellation: 'disabled',
        });
      } finally {
        pending = el.disabled = false;
      }
    }
    el.addEventListener('click', post);
    return () => el.removeEventListener('click', post);
  },
});
"#
                    ).as_bytes(),
                    "text/javascript; charset=utf-8",
                );
                &JS
            }

            /// Fingerprinted module URL for the page head.
            pub fn script() -> String {
                Self::asset().url("/askamastar/actions.js")
            }

            /// POST routes and the two same-origin modules they use.
            pub fn router() -> $crate::axum::Router<$state> {
                $crate::axum::Router::new()
                    $(.route($path, $crate::axum::routing::post($handler)))+
                    .route_layer($crate::axum::middleware::from_fn($crate::askama_datastar::require_datastar_on_post))
                    .route("/askamastar/actions.js", $crate::axum::routing::get(Self::asset().serve()))
                    .route("/askamastar/datastar.js", $crate::axum::routing::get($crate::askama_datastar::script::serve))
            }
        }
    };
}

#[cfg(test)]
mod tests {
    async fn get() {}
    async fn post() {}

    actions! { Actions(()) { get => "/read", post => "/submit" } }

    #[test]
    fn handlers_can_share_axum_helper_names() {
        let _router = Actions::router();
        assert!(Actions::script().starts_with("/askamastar/actions.js?v="));
        assert_eq!(Actions::ALL.get, "get");
        assert_eq!(Actions::ALL.post, "post");
    }
}
