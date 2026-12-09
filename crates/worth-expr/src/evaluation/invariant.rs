//! Lookups that a fact admission or compilation established guarantees: a
//! plan index inside its table, an operand value of its admitted shape, or a
//! stack entry a complete step left. None fails for an admitted program over
//! checked inputs; each failure denies with [`Error::invariant`] instead of
//! panicking.

use crate::error::{Error, ExpressionResult};

pub(super) trait Established<T> {
    /// The value, or an invariant denial naming the broken `fact`.
    fn established(self, fact: &'static str) -> ExpressionResult<T>;
}

impl<T> Established<T> for Option<T> {
    fn established(self, fact: &'static str) -> ExpressionResult<T> {
        self.ok_or_else(|| Error::invariant(fact))
    }
}
