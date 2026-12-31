//! Outcome of committing a [`ConflictReview`].

use worth_home::Receipt;
use worth_query_decl::WorthProgram;

use super::{Conflict, ConflictReview};

/// What committing a [`ConflictReview`] did.
pub enum LandingOutcome<P: WorthProgram> {
    /// The operation landed atomically; `receipt` carries its commit and stamp.
    Landed { receipt: Receipt },
    /// A merge review is not ready (unresolved/reopened conflict, failing gate,
    /// or unmet quorum). Nothing landed.
    NotReady {
        review: ConflictReview<P>,
        reopened: Vec<Conflict>,
    },
}

impl<P: WorthProgram> std::fmt::Debug for LandingOutcome<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Landed { receipt } => f.debug_struct("Landed").field("receipt", receipt).finish(),
            Self::NotReady { review, reopened } => f
                .debug_struct("NotReady")
                .field("review", review)
                .field("reopened", reopened)
                .finish(),
        }
    }
}
