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

#[cfg(not(verus_keep_ghost))]
impl Error {
    /// The stable facts of this refusal: its code, its kind, whether a
    /// retry can succeed, its S8 posture, its HTTP status and a fix hint.
    /// Every merge refusal is S8-safe: it names commits, counters and plan
    /// subjects of the merge itself, never a row withheld from the caller.
    #[rustfmt::skip]
    pub const fn spec(&self) -> worth_id::ErrorSpec {
        use worth_id::RefusalKind::{Internal, NotFound, Unavailable, Validation};
        match self {
            Self::CounterOutOfRange => row("MERGE_COUNTER_OUT_OF_RANGE", Validation, 422, "Widen the counter's column, or resolve the counter by hand."),
            Self::ForeignCounterEvents => row("MERGE_FOREIGN_COUNTER_EVENTS", Validation, 422, "Re-read both sides; list each counter event once, in order."),
            Self::UnionOnlyRemoval { .. } => row("MERGE_UNION_ONLY_REMOVAL", Validation, 422, "Restore the removed member, or change the set's merge policy."),
            Self::HistoryUnavailable { .. } => row("MERGE_HISTORY_UNAVAILABLE", Internal, 409, "Merge from commits the home still retains."),
            Self::WalkBudgetExhausted => row("MERGE_WALK_BUDGET_EXHAUSTED", Unavailable, 503, "Raise the history walk's budget, or merge closer commits."),
            Self::EmptyIntersection => row("MERGE_NO_COMMON_ANCESTOR", NotFound, 409, "Merge branches that share history."),
            Self::DuplicatePlanSubject => row("MERGE_DUPLICATE_PLAN_SUBJECT", Validation, 422, "Give each subject of the merge plan one resolution."),
            Self::MalformedPlanDigest => row("MERGE_MALFORMED_PLAN_DIGEST", Validation, 400, "Pass the 64 hexadecimal digits a merge plan digest displays as."),
        }
    }
}

/// One row of the [`Error::spec`] table: final and S8-safe.
#[cfg(not(verus_keep_ghost))]
const fn row(
    code: &'static str,
    kind: worth_id::RefusalKind,
    http_status: u16,
    fix_hint: &'static str,
) -> worth_id::ErrorSpec {
    worth_id::ErrorSpec {
        code,
        kind,
        retryable: false,
        s8_oracle_safe: true,
        http_status,
        fix_hint,
    }
}
