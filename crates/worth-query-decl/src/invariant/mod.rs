//! Business invariants checked against each candidate.

mod rows;
mod rule;
mod scope;

pub use rows::{Row, ScopeRows, StoredRow};
pub use rule::{RuleDecl, Violation, WorthInvariant};
pub use scope::{ChangedKey, KeyChange, RowsAreReadInCheck, Scope, ScopeSelect};
