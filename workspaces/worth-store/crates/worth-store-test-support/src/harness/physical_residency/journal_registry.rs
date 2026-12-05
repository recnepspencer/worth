//! Journal namespace declared by physical Store test homes.
use worth_store_ordered_journal::facade::{
    OrderedJournalRegistry, RELATIONAL_BRANCH_TRANSITIONS, RELATIONAL_CANONICAL_COMMITS,
};
/// A third, owner-free journal so courts can bundle entries of three journals.
pub const COURT_LEDGER: &str = "court.ledger";

pub(super) fn declaration() -> OrderedJournalRegistry {
    OrderedJournalRegistry::declare(
        2,
        &[
            RELATIONAL_CANONICAL_COMMITS,
            RELATIONAL_BRANCH_TRANSITIONS,
            COURT_LEDGER,
        ],
        &["home", "relational.checkpoint"],
    )
    .unwrap()
}
