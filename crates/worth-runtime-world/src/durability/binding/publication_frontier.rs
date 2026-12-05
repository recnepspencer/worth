//! The committed occurrence is the frontier: both become visible under one gate.
use super::{WorldDurableArtifact, WorldDurableMediumBinding};
use crate::durability::WorldRecord;
use crate::retention::frontier_index::PublishedFrontierRoot;
use worth_foundational_identities::facade::CanonicalDigestId;

impl WorldDurableMediumBinding {
    /// Called while the occurrence journal's gate still holds the publication,
    /// so frontiers are appended in journal order.
    pub(super) fn record_frontier(
        &self,
        committed: &WorldDurableArtifact,
        position: u64,
        digest: &CanonicalDigestId,
    ) {
        let WorldRecord::Occurrence { open, stamp, .. } = committed.record() else {
            return;
        };
        let root = PublishedFrontierRoot::new(open.commit.ordinal(), Some(*digest.bytes()));
        self.frontiers.record(position, stamp.observed, root);
    }
}
