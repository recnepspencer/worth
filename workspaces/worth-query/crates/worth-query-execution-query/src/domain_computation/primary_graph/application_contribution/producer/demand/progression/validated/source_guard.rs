//! What a demand does when a commit replaced the source it names. The rule
//! is applied once, before the row is begun, so nothing is claimed.

use super::*;

/// Whether the disclosed source is still the one the demand names.
pub enum SourceGuard {
    Named,
    Replaced,
}

mod coordination;
