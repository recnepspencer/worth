//! The installed row ability at the selected truth and current security bases.
use crate::domain_computation::authorization::eligibility::GovernedReach;
use worth_relational::facade::{identity::EntityId, snapshots::SnapshotHandle};

pub(super) struct RowAudience {
    current: Option<GovernedReach>,
    truth: Option<GovernedReach>,
    security: SnapshotHandle,
}

impl RowAudience {
    pub(super) fn new(
        current: Option<GovernedReach>,
        truth: Option<GovernedReach>,
        security: SnapshotHandle,
    ) -> Self {
        Self { current, truth, security }
    }

    pub(super) fn contains(&self, root: EntityId) -> bool {
        self.truth
            .as_ref()
            .is_some_and(|reach| reach.contains(root))
            && self
                .current
                .as_ref()
                .is_some_and(|reach| reach.contains(root))
    }

    pub(super) fn roots(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.truth
            .iter()
            .flat_map(GovernedReach::scopes)
            .filter(|&root| {
                self.current
                    .as_ref()
                    .is_some_and(|reach| reach.contains(root))
            })
    }

    pub(super) fn matches_security(&self, snapshot: &SnapshotHandle) -> bool {
        self.security.runtime_instance_id() == snapshot.runtime_instance_id()
            && self.security.branch_id() == snapshot.branch_id()
            && self.security.version_id() == snapshot.version_id()
    }
}
