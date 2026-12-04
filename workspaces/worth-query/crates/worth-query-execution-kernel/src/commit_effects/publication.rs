//! Borrow the candidate's canonical change and its atomic publication authority.

use worth_relational::facade::history::{CommitId, RelationalDescriptiveTouch};
use worth_relational::facade::lineage::LineageEventRecord;
use worth_relational::facade::mvcc::{
    CompanionPreflightStop, PreparedPublicationCompanionEffect, PublicationCompanionPreflight,
};

pub enum CommitChanges<'commit> {
    Exact {
        touches: &'commit [RelationalDescriptiveTouch],
        lineage: &'commit [LineageEventRecord],
    },
    Unavailable,
}

pub struct CommitChange<'commit> {
    pub commit: CommitId,
    pub changes: CommitChanges<'commit>,
}

pub struct CommitPublication<'effect, 'commit> {
    change: CommitChange<'commit>,
    preflight: &'effect mut PublicationCompanionPreflight<'commit>,
}

impl<'effect, 'commit> CommitPublication<'effect, 'commit> {
    /// Borrow the emitted change and the one candidate that can install its effect.
    pub fn into_parts(
        self,
    ) -> (
        CommitChange<'commit>,
        &'effect mut PublicationCompanionPreflight<'commit>,
    ) {
        (self.change, self.preflight)
    }
}

/// Prepares derived state for atomic installation by native publication.
pub trait CommitPublicationConsumer {
    fn stage_publication(
        &self,
        publication: CommitPublication<'_, '_>,
    ) -> Result<PreparedPublicationCompanionEffect, CompanionPreflightStop>;
}

pub fn prepare_publication(
    preflight: &mut PublicationCompanionPreflight<'_>,
    consumer: &impl CommitPublicationConsumer,
) -> Result<PreparedPublicationCompanionEffect, CompanionPreflightStop> {
    let canonical = preflight.canonical_commit();
    let changes = match canonical.descriptive_touches().exact_touches() {
        Some(touches) => CommitChanges::Exact {
            touches,
            lineage: canonical.lineage_events(),
        },
        None => CommitChanges::Unavailable,
    };
    let change = CommitChange {
        commit: canonical.commit.commit_id,
        changes,
    };
    consumer.stage_publication(CommitPublication { change, preflight })
}
