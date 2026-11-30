//! A reference's protection or tag, recorded with the decision that set it.
use super::movement::decides;
use super::{DurableWorldHead, WorldDurableFrameDenial};
use crate::branch::{BranchProtectionState, FrontierTag};
use worth_foundational::facade::HomeIncarnation;
use worth_proof::{ReferenceMoveDecision, ReferenceMoveKind};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WorldReferencePolicyChange {
    /// Audit of one protection change: the new rules, and who changed them.
    Protection {
        state: BranchProtectionState,
        decision: ReferenceMoveDecision,
    },
    Tag(FrontierTag),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct WorldReferencePolicyRecord {
    pub(crate) head: DurableWorldHead,
    pub(crate) change: WorldReferencePolicyChange,
    pub(crate) publishing_incarnation: HomeIncarnation,
}

impl WorldReferencePolicyRecord {
    pub(in crate::durability) fn validate_description(
        &self,
    ) -> Result<(), WorldDurableFrameDenial> {
        let WorldReferencePolicyChange::Protection { state, decision } = &self.change else {
            return Ok(());
        };
        let decided = decides(
            decision,
            ReferenceMoveKind::Administer,
            self.head.incarnation.ordinal(),
            self.head.generation.get(),
        ) && decision.abilities.administer
            && decision.scope.protection_epoch.checked_add(1) == Some(state.epoch);
        if decided {
            Ok(())
        } else {
            Err(WorldDurableFrameDenial::IdentityMismatch)
        }
    }
}
