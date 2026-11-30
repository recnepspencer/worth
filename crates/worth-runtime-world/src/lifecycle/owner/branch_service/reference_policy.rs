//! Deciding, recording and reading what governs a reference.
use super::*;
use crate::branch::{
    BranchProtection, BranchProtectionDenial, BranchProtectionState, FrontierTag, HomeFrontierId,
    RuntimeWorldReferenceDenial as Denial, TagName, WorldProductPolicyPermit,
};
use crate::durability::{
    WorldArtifactInput, WorldDurableArtifact, WorldDurablePublicationStop as Stop,
    WorldDurableSettlementStop as Settlement, WorldHeadInput, WorldReferencePolicyChange,
};
use crate::retention::frontier_pin::{HomeRootManifest, PinId};
use worth_execution::ExecutionRequest;
use worth_proof::{
    AdmittedReferenceMove, InstalledReferenceMoveAuthority, ReferenceMoveDecision,
    ReferenceMoveKind, ReferenceMoveScope,
};

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(super) fn install_reference_move_authority(
        &self,
        authority: InstalledReferenceMoveAuthority,
    ) -> bool {
        self.state.move_authority.set(authority).is_ok()
    }

    /// What a decision about this move must be made for. The authorization
    /// owner reads it, decides, and the move proves nothing changed since.
    pub(super) fn reference_move_scope(
        &self,
        target: &ProductBranchObservation,
        authority: &ProductBranchObservation,
        kind: ReferenceMoveKind,
    ) -> Result<ReferenceMoveScope, Denial> {
        let cell = self.policy_cell(target)?;
        self.policy_cell(authority)?;
        Ok(ReferenceMoveScope {
            home_incarnation: self.recorded_home_incarnation(),
            ref_incarnation: target.lifecycle_incarnation().ordinal(),
            expected_revision: target.reference_generation().get(),
            move_kind: kind,
            authority_ref: authority.lifecycle_incarnation().ordinal(),
            auth_epoch: authority.reference_generation().get(),
            protection_epoch: cell.protection_state().epoch,
        })
    }

    /// Bind a decision of the installed authorization owner to the head it was
    /// made for. The move itself is judged again when it happens.
    pub(super) fn admit_reference_move(
        &self,
        target: ProductBranchObservation,
        admitted: &AdmittedReferenceMove,
    ) -> Result<ProductBranchObservation, Denial> {
        let decision = self
            .state
            .move_authority
            .get()
            .and_then(|authority| authority.admit(admitted))
            .ok_or(Denial::Protection(
                BranchProtectionDenial::UnrecognizedAuthority,
            ))?;
        if decision.scope.home_incarnation != self.recorded_home_incarnation() {
            return Err(Denial::Protection(BranchProtectionDenial::PermitMismatch));
        }
        self.policy_cell(&target)?
            .would_admit(decision.scope.move_kind, Some(&decision))
            .map_err(Denial::Protection)?;
        Ok(target.with_decision(decision))
    }

    pub(super) fn branch_protection(
        &self,
        occurrence: ProductBranchIncarnation,
    ) -> Result<BranchProtectionState, Denial> {
        Ok(self.policy_cell_of(occurrence)?.protection_state())
    }

    pub(super) fn frontier_tag(
        &self,
        occurrence: ProductBranchIncarnation,
    ) -> Result<Option<FrontierTag>, Denial> {
        Ok(self.policy_cell_of(occurrence)?.frontier_tag())
    }

    /// Change the rules under the decision bound to `target`, and record both.
    pub(super) fn set_branch_protection(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        rules: BranchProtection,
    ) -> Result<BranchProtectionState, Denial> {
        let decision = *target.move_decision().ok_or(Denial::Protection(
            BranchProtectionDenial::AdministerAbilityRequired,
        ))?;
        let (_operation, cell) = self.begin_policy_operation(request, target)?;
        let permit = cell.begin_protection_change(rules, &decision)?;
        let state = permit.next().protection;
        let settled = self.publish_policy(
            request,
            target,
            permit,
            WorldReferencePolicyChange::Protection { state, decision },
        )?;
        Ok(settled.protection)
    }

    /// Make `sealed`, forked from `tagged`, the immutable tag its name says, for
    /// the frontier `pin` keeps.
    pub(super) fn tag_reference(
        &self,
        request: &ExecutionRequest<'_, '_>,
        sealed: &ProductBranchObservation,
        tagged: &ProductBranchObservation,
        pin: PinId,
        manifest: &HomeRootManifest,
    ) -> Result<FrontierTag, Denial> {
        if TagName::of_reference(sealed.branch_identity().name()).is_none() {
            return Err(Denial::NotTagName);
        }
        // The tag's own commit is the fork cut from the tagged one, untouched.
        // Its branch is the tag's alone, so it stays there for good.
        if sealed.parent_commit() != Some(tagged.selected_commit())
            || tagged.reference_generation().advance() != Ok(sealed.reference_generation())
        {
            return Err(Denial::HeadMoved);
        }
        let tag = FrontierTag::new(
            HomeFrontierId::of(manifest),
            pin,
            tagged.lifecycle_incarnation().ordinal(),
            tagged.reference_generation().get(),
        );
        let (_operation, cell) = self.begin_policy_operation(request, sealed)?;
        let permit =
            cell.begin_tagging(sealed, tag)
                .map_err(|denial| match Denial::from(denial) {
                    Denial::Protection(BranchProtectionDenial::ImmutableTag) => {
                        Denial::TagAlreadyExists
                    }
                    denial => denial,
                })?;
        self.publish_policy(
            request,
            sealed,
            permit,
            WorldReferencePolicyChange::Tag(tag),
        )?;
        Ok(tag)
    }

    fn begin_policy_operation(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
    ) -> Result<
        (
            crate::lifecycle::owner::RuntimeWorldOperationReservation,
            ProductBranchReferenceCell,
        ),
        Denial,
    > {
        let cell = self.policy_cell(target)?;
        let operation = self
            .reserve_creation_operation()
            .map_err(|()| Denial::OwnerUnavailable)?;
        port::admit_branch_gesture(request).map_err(Denial::Request)?;
        Ok((operation, cell))
    }

    fn publish_policy(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        permit: WorldProductPolicyPermit,
        change: WorldReferencePolicyChange,
    ) -> Result<crate::branch::ReferencePolicyState, Denial> {
        let Some(binding) = self.state.durable.as_ref() else {
            return match request.consult() {
                Ok(()) => Ok(permit.finalize()),
                Err(cause) => {
                    permit.proven_no_effect();
                    Err(Denial::Request(cause))
                }
            };
        };
        let subject = WorldHeadInput::from_observation(target).and_then(|head| {
            WorldDurableArtifact::from_input(
                WorldArtifactInput::ReferencePolicy {
                    head,
                    change,
                    publishing_incarnation: binding.binding().incarnation(),
                },
                request,
            )
        });
        let subject = match subject {
            Ok(subject) => subject,
            Err(cause) => {
                permit.proven_no_effect();
                return Err(Denial::Durable(cause));
            }
        };
        match binding.publish_until_settled(&subject, request, None) {
            Ok(_) => Ok(permit.finalize()),
            Err(Settlement::Publication(Stop::Refused(refusal))) => {
                permit.proven_no_effect();
                Err(Denial::Durable(refusal.into_cause()))
            }
            Err(Settlement::Publication(Stop::Busy)) => {
                permit.proven_no_effect();
                Err(Denial::Busy)
            }
            Err(Settlement::Publication(Stop::BlockedByPriorBarrier { .. })) => {
                permit.proven_no_effect();
                Err(Denial::ReopenRequired)
            }
            Err(Settlement::PendingRequest(cause)) => Err(Denial::PendingRequest(cause)),
            Err(Settlement::Publication(_)) => Err(Denial::ReopenRequired),
        }
    }

    fn policy_cell(
        &self,
        target: &ProductBranchObservation,
    ) -> Result<ProductBranchReferenceCell, Denial> {
        self.policy_cell_of(target.lifecycle_incarnation())
    }

    fn policy_cell_of(
        &self,
        occurrence: ProductBranchIncarnation,
    ) -> Result<ProductBranchReferenceCell, Denial> {
        if !self.branch_service_is_available() {
            return Err(Denial::OwnerUnavailable);
        }
        if occurrence.owner_identity() != self.owner_identity() {
            return Err(Denial::BranchUnavailable);
        }
        self.state
            .branches
            .branch_cell_by_lifecycle(occurrence)
            .ok_or(Denial::BranchUnavailable)
    }

    fn recorded_home_incarnation(&self) -> u64 {
        self.state
            .durable
            .as_ref()
            .map_or(0, |binding| binding.binding().incarnation().get())
    }
}

/// A decision recorded with the retirement or adoption it admitted.
pub(super) fn recorded_decision(
    observed: &ProductBranchObservation,
) -> Option<ReferenceMoveDecision> {
    observed.move_decision().copied()
}
