//! The one way a merge kernel refuses.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// Why a merge kernel has no answer.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Error {
        /// The exact sum of a counter lies outside the column's integer type.
        CounterOutOfRange,
        /// One counter event is listed with two payloads, or out of order.
        ForeignCounterEvents,
        /// A set that only grows lost the member with this add tag.
        UnionOnlyRemoval { tag: u64 },
        /// A commit the answer depends on is not retained.
        HistoryUnavailable { missing: u64 },
        /// The walk read as many commits as its budget allowed.
        WalkBudgetExhausted,
        /// The two commits have no common ancestor.
        EmptyIntersection,
        /// A merge plan names the same subject twice.
        DuplicatePlanSubject,
        /// Text that is not 64 hexadecimal digits named a merge plan digest.
        MalformedPlanDigest,
    }
}

#[cfg(not(verus_keep_ghost))]
impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CounterOutOfRange => formatter.write_str(
                "the merged counter does not fit its column; widen the column or resolve by hand",
            ),
            Self::ForeignCounterEvents => formatter.write_str(
                "counter events must be strictly ascending with one payload each; reread both sides",
            ),
            Self::UnionOnlyRemoval { tag } => write!(
                formatter,
                "add tag {tag} was removed from a union-only set; restore it or change the policy",
            ),
            Self::HistoryUnavailable { missing } => write!(
                formatter,
                "commit {missing} is not retained; the walk needs it to answer",
            ),
            Self::WalkBudgetExhausted => formatter
                .write_str("the history walk used its whole budget; retry with a larger budget"),
            Self::EmptyIntersection => {
                formatter.write_str("the two commits share no common ancestor")
            }
            Self::DuplicatePlanSubject => formatter
                .write_str("a merge plan lists one subject twice; give each subject one resolution"),
            Self::MalformedPlanDigest => formatter
                .write_str("a merge plan digest is 64 hexadecimal digits, as its Display writes it"),
        }
    }
}

#[cfg(not(verus_keep_ghost))]
impl std::error::Error for Error {}
