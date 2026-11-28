//! A parse problem with the place it comes from.

use std::error::Error;
use std::fmt::{self, Write as _};

use satz::Origin;

/// One problem of a parsed input: where it is and what is wrong, as the
/// context's error enum `K`.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem<K> {
    origin: Origin,
    kind: K,
}

impl<K> Problem<K> {
    /// A problem of `kind` at `origin`.
    #[must_use]
    pub fn new(origin: Origin, kind: K) -> Self {
        Self { origin, kind }
    }

    /// Where the problem is.
    #[must_use]
    pub fn origin(&self) -> &Origin {
        &self.origin
    }

    /// What is wrong.
    #[must_use]
    pub fn kind(&self) -> &K {
        &self.kind
    }
}

impl<K: fmt::Display> fmt::Display for Problem<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.origin, self.kind)
    }
}

/// Displays as `{origin}: {kind}`, so its chain continues with the kind's
/// source and each cause prints once.
impl<K: Error + 'static> Error for Problem<K> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.kind.source()
    }
}

/// `error` and each of its causes, joined by `: `.
pub(crate) fn chained(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let _ = write!(text, ": {cause}");
        source = cause.source();
    }
    text
}
