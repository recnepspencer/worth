//! The installed row ability at the selected truth and current security bases.
use crate::domain_computation::authorization::eligibility::GovernedReach;
use worth_relational::facade::{identity::EntityId, snapshots::SnapshotHandle, transactions::RelationalExecutionDenialCause};

#[derive(Clone)]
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

    /// A fork ceiling can change on another branch with no local basis move.
    /// Reuse carries the immutable reach sets actually admitted this time.
    pub(super) fn shares_scope_facts(&self, other: &Self) -> bool {
        let same = |left: &Option<GovernedReach>, right: &Option<GovernedReach>| match (left, right) {
            (Some(left), Some(right)) => left.shares_scope_facts(right),
            (None, None) => true,
            _ => false,
        };
        self.matches_security(&other.security)
            && same(&self.current, &other.current)
            && same(&self.truth, &other.truth)
    }

    pub(super) fn retained_clone_bytes(&self) -> Result<u64, RelationalExecutionDenialCause> {
        self.current.iter().chain(self.truth.iter()).try_fold(0_u64, |total, reach| {
            total.checked_add(reach.retained_ceiling_bytes()?)
        }).ok_or(RelationalExecutionDenialCause::ChargedBytesOverflow)
    }
}
