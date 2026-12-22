//! What a template can give where an address takes a value.

/// A value for a field of type `T`: a `T`, or a reference to one, which is what a template passes for a field of its
/// own. A `String` may be given as a `&str`.
pub trait Arg<T> {
    /// The value, cloned from behind a reference.
    fn arg(self) -> T;
}

impl<T> Arg<T> for T {
    fn arg(self) -> T {
        self
    }
}

impl<T: Clone> Arg<T> for &T {
    fn arg(self) -> T {
        self.clone()
    }
}

/// What a loop in a template runs over.
impl<T: Clone> Arg<T> for &&T {
    fn arg(self) -> T {
        (**self).clone()
    }
}

impl Arg<String> for &str {
    fn arg(self) -> String {
        self.to_owned()
    }
}

impl Arg<String> for &&str {
    fn arg(self) -> String {
        (*self).to_owned()
    }
}

/// `Some(id)` in a template is `Some` of a reference.
impl<T: Clone> Arg<Option<T>> for Option<&T> {
    fn arg(self) -> Option<T> {
        self.cloned()
    }
}
