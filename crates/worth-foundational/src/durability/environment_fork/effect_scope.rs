//! The external effect classes a scoped fork sends.
//!
//! A class is the declared identifier of an external effect. A scope is
//! recorded with its fork when the fork is declared and never changes; every
//! class it does not name stays in the fork.

use std::collections::BTreeSet;

/// The admitted classes, in one canonical order.
#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct ForkEffectScope {
    classes: BTreeSet<String>,
}

impl ForkEffectScope {
    /// A scope that admits nothing.
    pub const fn empty() -> Self {
        Self {
            classes: BTreeSet::new(),
        }
    }

    /// Admit one more class.
    pub fn admit(&mut self, class: impl Into<String>) {
        self.classes.insert(class.into());
    }

    pub fn admits(&self, class: &str) -> bool {
        self.classes.contains(class)
    }

    /// Every admitted class, in canonical order.
    pub fn classes(&self) -> impl ExactSizeIterator<Item = &str> {
        self.classes.iter().map(String::as_str)
    }

    pub fn is_empty(&self) -> bool {
        self.classes.is_empty()
    }
}

impl<Class: Into<String>> FromIterator<Class> for ForkEffectScope {
    fn from_iter<Classes: IntoIterator<Item = Class>>(classes: Classes) -> Self {
        Self {
            classes: classes.into_iter().map(Into::into).collect(),
        }
    }
}
