//! Reviewed merges: proposed, resolved, sealed and approved through the Home's
//! durable branch custody.
//!
//! A proposal never moves its target. Its conflicts are resolved in a durable
//! session whose every transition names the session revision it saw, so two
//! resumers never both win. Sealing fixes the authored draft. Materialization
//! can bind a settled candidate into its digest. Approval uses the bound
//! packet and moves the reviewed target once.
//!
//! ```
//! use worth_query_host::facade::branches::*;
//! use worth_query_host::facade::product::WorthQueryProductBranch;
//! use worth_query_host::{InstallableProgram, Session};
//!
//! fn review<P: InstallableProgram>(
//!     agent: &Session<'_, P>,
//!     approver: &Session<'_, P>,
//!     redline: WorthQueryProductBranch,
//! ) -> Result<ProductRevision, BranchDenial> {
//!     let main = agent.branch();
//!     let head = agent.branches().observe(main)?;
//!     let proposal = match agent.branches().propose_merge(
//!         main,
//!         head.revision(),
//!         redline,
//!         BranchRequestKey::new("redline-1")?,
//!     )? {
//!         ProposeOutcome::AlreadyCurrent { revision } => return Ok(revision),
//!         ProposeOutcome::Unresolvable(_) | ProposeOutcome::Resumed(_) => {
//!             return Err(BranchDenial::ConflictNotResolvable)
//!         }
//!         ProposeOutcome::Proposed(proposal) => proposal,
//!         ProposeOutcome::Conflicted(mut session) => {
//!             while let Some(conflict) = session.next_unresolved(agent)? {
//!                 match conflict {
//!                     MergeConflict::Value(field) => session.resolve_field(agent, field.take_source()?)?,
//!                     MergeConflict::Relation(edge) => session.resolve_relation(agent, edge, RelationResolution::KeepSource)?,
//!                     MergeConflict::Lifecycle(record) => session.resolve_lifecycle(agent, record, LifecycleResolution::AcceptDelete)?,
//!                     MergeConflict::Naming(name) => session.resolve_naming(agent, name.naming(NamingResolutionPosture::KeepSourceLineage)?)?,
//!                 }
//!             }
//!             session.seal_and_submit(agent)?
//!         }
//!     };
//!     let packet = approver.branches().review_packet(proposal.id())?;
//!     approver
//!         .branches()
//!         .approve_merge(main, &proposal, packet.digest(), head.revision(), BranchRequestKey::new("settle-1")?)
//!         .map(|approved| approved.settled_revision())
//! }
//! ```

mod approval;
mod archive;
mod import;
mod import_authoring;
mod materialization;
mod occurrence;
mod options;
mod pinned;
mod proposal;
mod provenance;
mod reconcile;
mod recovery;
mod session;
mod session_choice;

pub use approval::{ApprovedMerge, CompleteRefused};
pub use archive::{ReviewArchive, ReviewArchiveDigest};
pub use materialization::MaterializedReview;
pub(in crate::application_home) use materialization::REVIEW_BRANCH_PREFIX;
pub use options::{BranchRequestKey, BRANCH_REQUEST_KEY_MAXIMUM_BYTES};
pub use proposal::{MergeProposal, ProposeOutcome, ResumedReview};
pub use provenance::{CommitProvenance, CommitProvenanceKind, MergeOccurrenceState};
pub use session::{MergeSession, Open, Resolved};
pub use session_choice::{
    FieldResolution, LifecycleConflict, MergeConflict, NamingResolution, RelationConflict,
    UnresolvedConflict,
};

use crate::application_home::HomeReviewId;
use std::sync::{Arc, Weak};

use super::BranchDenial;
use crate::application_home::owned_holds::OwnedRuntimeHolds;

/// A live review handle is affine to the Home that issued it. The durable
/// review id can be resumed after reopen without keeping runtime custody alive.
#[derive(Clone, Debug)]
struct ReviewHandleHome(Weak<OwnedRuntimeHolds>);

impl ReviewHandleHome {
    fn issued_by(home: &Arc<OwnedRuntimeHolds>) -> Self {
        Self(Arc::downgrade(home))
    }

    fn require(&self, home: &Arc<OwnedRuntimeHolds>) -> Result<(), BranchDenial> {
        std::ptr::eq(self.0.as_ptr(), Arc::as_ptr(home))
            .then_some(())
            .ok_or(BranchDenial::ReviewNotFound)
    }

    fn require_same(&self, other: &Self) -> Result<(), BranchDenial> {
        self.0
            .ptr_eq(&other.0)
            .then_some(())
            .ok_or(BranchDenial::ReviewNotFound)
    }
}

/// One reviewed merge's identity in its Home: its session and its proposal.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MergeReviewId(pub(super) HomeReviewId);

impl MergeReviewId {
    /// The number a caller keeps to resume the review.
    pub const fn ordinal(self) -> u64 {
        self.0.ordinal()
    }

    /// The review a caller kept the number of. An unknown one refuses where it
    /// is resumed.
    pub const fn from_ordinal(ordinal: u64) -> Self {
        Self(HomeReviewId::from_ordinal(ordinal))
    }
}
