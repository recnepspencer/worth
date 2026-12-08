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
        /// The commit has no parent.
        RootCommit,
        /// The commit has two parents and the caller named neither.
        ParentNotNamed,
        /// The commit has no parent at this index.
        NoSuchParent { index: u8 },
        /// The merged commit belongs to another history.
        ForeignOwner,
        /// The branch no longer selects the merge's first parent.
        MainlineMoved,
        /// The merged commit is not retained.
        SourceUnavailable,
        /// A commit cannot be merged into itself.
        SameCommit,
        /// A commit the answer depends on is not retained.
        HistoryUnavailable { missing: u64 },
        /// The walk read as many commits as its budget allowed.
        WalkBudgetExhausted,
        /// The two commits have no common ancestor.
        EmptyIntersection,
        /// A merge plan names the same subject twice.
        DuplicatePlanSubject,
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
            Self::RootCommit => formatter.write_str("a root commit has no parent to diff against"),
            Self::ParentNotNamed => formatter
                .write_str("a merge commit has two parents; name the mainline or the merged source"),
            Self::NoSuchParent { index } => {
                write!(formatter, "the commit has no parent at index {index}")
            }
            Self::ForeignOwner => {
                formatter.write_str("the merged commit belongs to another history")
            }
            Self::MainlineMoved => formatter.write_str(
                "the branch moved since the merge was planned; plan it again from the new head",
            ),
            Self::SourceUnavailable => formatter
                .write_str("the merged commit is not retained; restore it before merging"),
            Self::SameCommit => formatter.write_str("a commit cannot be merged into itself"),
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
        }
    }
}

#[cfg(not(verus_keep_ghost))]
impl std::error::Error for Error {}
