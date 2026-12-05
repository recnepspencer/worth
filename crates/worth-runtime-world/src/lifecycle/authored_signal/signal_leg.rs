//! Prepare a recovered mixed original's planned Signal leg through the real
//! Bridge projection owner, at the original's recorded Signal basis.
use super::*;
use crate::publication::durable_signal::{WorldDurableSignalAdvance, WorldDurableSignalBacking};
use worth_foundational::facade::CompositeAttemptAssociation;
use worth_runtime_bridge::facade::{
    BridgeDurableDefinitionPublicationDenial, BridgePlannedSignalLeg,
    BridgePreparedAuthoredSignalLeg, BridgeReadmittedAuthoredAssembly,
};
use worth_signal::facade::durability::SignalCompositeAdvanceBinding;

/// Why a recovered planned Signal leg could not begin. Every refusal
/// precedes any Signal effect.
#[derive(Debug)]
pub enum WorldSignalLegDenial {
    /// Only a Bridge projection owner prepares an authored definition leg.
    BridgeUnavailable,
    /// The recovered open belongs to another receiver or incarnation.
    ForeignOpen,
    /// The current program does not prepare the recorded leg.
    Bridge(Box<BridgeDurableDefinitionPublicationDenial>),
    /// Signal no longer stands at the original's recorded basis.
    SourceMoved,
    Signal(Box<SignalDurableAdvanceDenial>),
    Capacity,
}

/// The one recovered leg, bound to its original association and basis.
pub(crate) struct PreparedWorldSignalLeg {
    original: CompositeAttemptAssociation,
    assembly: Arc<BridgeReadmittedAuthoredAssembly>,
    definition: BridgePreparedAuthoredSignalLeg,
    binding: SignalCompositeAdvanceBinding,
    backing: WorldDurableSignalBacking,
}
impl PreparedWorldSignalLeg {
    /// The readmitted durable open and planned leg stand in for the lost live
    /// attempt. Only readmission mints a recovered record, from those rows.
    pub(crate) fn begin_recovered(
        self,
        request: ExecutionRequest<'_, '_>,
        original: &crate::recovery::RecoveredWorldPublicationRecord,
        issuer: &InstalledCompositeSignalPublicationOwner,
        cancellation: &worth_signal::facade::branch::SignalOwnerCancellationToken,
    ) -> Result<Arc<WorldDurableSignalAdvance>, WorldSignalLegDenial> {
        assert_eq!(
            original.open.association, self.original,
            "the recovered original binds its own Signal leg"
        );
        let grant = issuer.admit_original(self.binding.commitment());
        let mutation = self.assembly.signal_owner().mutation_port();
        let task = self
            .definition
            .begin_composite(
                &mutation,
                request,
                self.binding,
                grant,
                &mut (),
                cancellation,
                |_| Ok(()),
            )
            .map_err(|cause| WorldSignalLegDenial::Bridge(Box::new(cause)))?;
        Ok(self.backing.retain(task))
    }
}

impl<D, I, E, Ctx, T> RuntimeWorldAuthoredSignalAttachment<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(crate) fn prepare_planned_signal_leg(
        &self,
        request: &ExecutionRequest<'_, '_>,
        planned: &BridgePlannedSignalLeg,
        expected: &worth_signal::facade::branch::AdmittedSignalBranchBasis,
        association: CompositeAttemptAssociation,
        staged: &mut Option<BridgePreparedAuthoredSignalLeg>,
    ) -> Result<PreparedWorldSignalLeg, WorldSignalLegDenial> {
        let assembly = self.signal_leg_assembly()?;
        if let Some(staged) = staged.as_ref() {
            if !staged.admits_signal_basis(expected) {
                return Err(WorldSignalLegDenial::SourceMoved);
            }
            let actual = staged
                .planned_leg(request)
                .map_err(|cause| WorldSignalLegDenial::Bridge(Box::new(cause)))?;
            if &actual != planned {
                return Err(WorldSignalLegDenial::Bridge(Box::new(
                    BridgeDurableDefinitionPublicationDenial::PlannedLegChanged,
                )));
            }
        }
        let backing = WorldDurableSignalBacking::reserve(request)
            .map_err(|_| WorldSignalLegDenial::Capacity)?;
        let binding = assembly
            .signal_owner()
            .mutation_port()
            .prepare_composite_binding(request, expected, association.clone())
            .map_err(|cause| WorldSignalLegDenial::Signal(Box::new(cause)))?;
        let definition = match staged.take() {
            Some(definition) => definition,
            None => Self::readmit_signal_leg(&assembly, request, planned, expected)?,
        };
        Ok(PreparedWorldSignalLeg {
            original: association,
            assembly,
            definition,
            binding,
            backing,
        })
    }

    pub(crate) fn prepare_recorded_signal_leg(
        &self,
        request: &ExecutionRequest<'_, '_>,
        planned: &BridgePlannedSignalLeg,
        expected: &worth_signal::facade::branch::AdmittedSignalBranchBasis,
    ) -> Result<BridgePreparedAuthoredSignalLeg, WorldSignalLegDenial> {
        let assembly = self.signal_leg_assembly()?;
        Self::readmit_signal_leg(&assembly, request, planned, expected)
    }

    fn signal_leg_assembly(
        &self,
    ) -> Result<Arc<BridgeReadmittedAuthoredAssembly>, WorldSignalLegDenial> {
        let WorldAuthoredSignalProjectionOwner::Bridge(owner) = &self.projection else {
            return Err(WorldSignalLegDenial::BridgeUnavailable);
        };
        owner
            .upgrade()
            .ok_or(WorldSignalLegDenial::BridgeUnavailable)
    }

    fn readmit_signal_leg(
        assembly: &BridgeReadmittedAuthoredAssembly,
        request: &ExecutionRequest<'_, '_>,
        planned: &BridgePlannedSignalLeg,
        expected: &worth_signal::facade::branch::AdmittedSignalBranchBasis,
    ) -> Result<BridgePreparedAuthoredSignalLeg, WorldSignalLegDenial> {
        let definition = assembly
            .prepare_recorded_signal_leg(request, planned, expected)
            .map_err(|cause| WorldSignalLegDenial::Bridge(Box::new(cause)))?;
        if !definition.admits_signal_basis(expected) {
            return Err(WorldSignalLegDenial::SourceMoved);
        }
        Ok(definition)
    }
}

use worth_execution::report::Disposition::{Final, Reauthorize, Retry};
use worth_execution::report::RetryHint::{AfterBackoff, AfterBasisAdvance};

crate::denial_report::world_denial_report!(WorldSignalLegDenial, "signal_leg", {
    Self::BridgeUnavailable => (
        "bridge_unavailable",
        "No Bridge projection owner can prepare the authored Signal leg.",
        (Unavailable, Final)
    ),
    Self::ForeignOpen => (
        "foreign_open",
        "The recovered open belongs to another World receiver.",
        (Authorization, Reauthorize)
    ),
    Self::Bridge(cause) => (
        "bridge",
        "Bridge refused preparation of the authored Signal leg.",
        (via crate::denial_report::bridge_definition(cause))
    ),
    Self::SourceMoved => (
        "source_moved",
        "The Signal branch moved beyond the recorded source basis.",
        (Conflict, Retry(AfterBasisAdvance))
    ),
    Self::Signal(cause) => (
        "signal",
        "Signal refused the authored definition publication.",
        (via crate::denial_report::signal_advance(cause))
    ),
    Self::Capacity => (
        "capacity",
        "No World retention capacity is available for the Signal leg.",
        (Exhausted, Retry(AfterBackoff))
    ),
});
