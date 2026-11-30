//! Why a branch's group state refuses a committed transition.

use worth_foundational::facade::AggregateIdentity;

use crate::contracts::aggregate_identity::transition::group::model::CanonicalGroupMemberIdentity;
use crate::contracts::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;

/// Why a committed group transition cannot apply to a branch's group state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GroupStateDenial {
    /// One commit carries two transitions for one scheme.
    DuplicateScheme { scheme_id: String },
    /// The transition's continuity rule differs from the scheme's history.
    RuleChanged { scheme_id: String },
    /// The named group is not in the posture the transition requires.
    GroupPosture {
        scheme_id: String,
        group: AggregateIdentity,
        detail: &'static str,
    },
    /// A next-state group has no members.
    EmptyGroup {
        scheme_id: String,
        group: AggregateIdentity,
    },
    /// One member would belong to two live groups of the scheme.
    MemberOverlap {
        scheme_id: String,
        member: CanonicalGroupMemberIdentity,
    },
    /// The lineage events disagree with the transition's own outcome.
    EventMismatch {
        scheme_id: String,
        detail: &'static str,
    },
    /// A cold group page the state needed is missing or damaged.
    StorageUnavailable(Cause),
    /// The reopened checkpoint recorded this branch's group state unavailable.
    CheckpointedUnavailable,
}

impl From<Cause> for GroupStateDenial {
    fn from(cause: Cause) -> Self {
        Self::StorageUnavailable(cause)
    }
}
