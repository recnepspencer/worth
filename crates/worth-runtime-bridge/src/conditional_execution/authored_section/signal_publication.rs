//! The recorded Signal leg names its prepared source, regardless of authored change kind.
use super::{
    BridgeDurableDefinitionCompletion, BridgeDurableDefinitionPublicationDenial as Denial,
    BridgePlannedProgrammeLeg, BridgePlannedSignalLeg, BridgePreparedAuthoredDefinitionPublication,
};
use crate::conditional_execution::BridgeReadmittedAuthoredAssembly;
use worth_execution::ExecutionRequest;
use worth_signal::facade::{
    branch::{AdmittedSignalBranchBasis, SignalOwnerCancellationToken},
    durability::{
        SignalCompositeAdvanceBinding, SignalDurableAdvanceTask, SignalDurableBranchMutationPort,
    },
    SignalError, SignalTransaction,
};

#[derive(Debug)]
pub enum BridgePreparedAuthoredSignalLeg {
    Definition(BridgePreparedAuthoredDefinitionPublication),
    Programme(BridgePreparedProgrammePublication),
}

pub struct BridgePreparedProgrammePublication {
    expected: worth_signal::facade::durability::SignalDurableBranchHandle,
    leg: BridgePlannedProgrammeLeg,
    candidate: worth_signal::facade::durability::SignalPreparedProgrammeTopology<()>,
}

impl std::fmt::Debug for BridgePreparedProgrammePublication {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BridgePreparedProgrammePublication")
            .field("source", &self.candidate.source())
            .finish_non_exhaustive()
    }
}
impl BridgePreparedProgrammePublication {
    pub(in crate::conditional_execution) fn candidate(
        &self,
    ) -> &worth_signal::facade::durability::SignalPreparedProgrammeTopology<()> {
        &self.candidate
    }
}

impl BridgeReadmittedAuthoredAssembly {
    pub fn prepare_recorded_signal_leg(
        &self,
        request: &ExecutionRequest<'_, '_>,
        leg: &BridgePlannedSignalLeg,
        expected: &AdmittedSignalBranchBasis,
    ) -> Result<BridgePreparedAuthoredSignalLeg, Denial> {
        let prepared = match leg {
            BridgePlannedSignalLeg::Definition(leg) => BridgePreparedAuthoredSignalLeg::Definition(
                self.prepare_planned_definition_publication(request, leg)?,
            ),
            BridgePlannedSignalLeg::Programme(leg) => BridgePreparedAuthoredSignalLeg::Programme(
                self.prepare_programme_publication(request, leg, expected)?,
            ),
        };
        if !prepared.admits_signal_basis(expected) {
            return Err(Denial::SourceBasisMismatch);
        }
        Ok(prepared)
    }

    pub fn prepare_programme_publication(
        &self,
        request: &ExecutionRequest<'_, '_>,
        leg: &BridgePlannedProgrammeLeg,
        expected: &AdmittedSignalBranchBasis,
    ) -> Result<BridgePreparedProgrammePublication, Denial> {
        let source = self.signal_owner().source_port();
        let descriptor = source.observe(leg.image().branch()).map_err(|cause| {
            Denial::Signal(Box::new(
                worth_signal::facade::durability::SignalDurableAdvanceDenial::Source(cause),
            ))
        })?;
        if descriptor.definition().digest() != leg.source() {
            return Err(Denial::SourceBasisMismatch);
        }
        let actual = source.readmit_descriptor(&descriptor).map_err(|cause| {
            Denial::Signal(Box::new(
                worth_signal::facade::durability::SignalDurableAdvanceDenial::Source(cause),
            ))
        })?;
        let candidate = self
            .signal_owner()
            .mutation_port()
            .prepare_programme_topology(expected, leg.image(), leg.runtime(), request)
            .map_err(|cause| Denial::Signal(Box::new(cause)))?;
        Ok(BridgePreparedProgrammePublication {
            expected: actual,
            leg: leg.clone(),
            candidate,
        })
    }
}
impl BridgePreparedAuthoredSignalLeg {
    pub fn admits_signal_basis(&self, expected: &AdmittedSignalBranchBasis) -> bool {
        match self {
            Self::Definition(definition) => definition.admits_signal_basis(expected),
            Self::Programme(programme) => {
                programme.expected.basis().admission_identity() == expected.admission_identity()
            }
        }
    }
    pub fn completion(&self) -> Option<BridgeDurableDefinitionCompletion> {
        match self {
            Self::Definition(definition) => Some(definition.completion()),
            Self::Programme(_) => None,
        }
    }
    pub fn planned_leg(
        &self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<BridgePlannedSignalLeg, Denial> {
        match self {
            Self::Definition(definition) => definition
                .planned_leg(execution)
                .map(BridgePlannedSignalLeg::Definition),
            Self::Programme(programme) => {
                Ok(BridgePlannedSignalLeg::Programme(programme.leg.clone()))
            }
        }
    }
    pub fn begin_composite<D, I, E, Ctx, T, F>(
        self,
        mutation: &SignalDurableBranchMutationPort<D, I, E, Ctx, T>,
        execution: ExecutionRequest<'_, '_>,
        binding: SignalCompositeAdvanceBinding,
        grant: worth_proof::AdmittedCompositeSignalPublication,
        runtime_ctx: &mut Ctx,
        cancellation: &SignalOwnerCancellationToken,
        apply: F,
    ) -> Result<SignalDurableAdvanceTask, Denial>
    where
        D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
        I: Copy + Ord + Send + Sync + 'static,
        T: Copy + Ord + Send + Sync + 'static,
        F: FnOnce(&mut SignalTransaction<'_, D, I, E, Ctx, T>) -> Result<(), SignalError>,
    {
        match self {
            Self::Definition(definition) => definition.begin_composite(
                mutation,
                execution,
                binding,
                grant,
                runtime_ctx,
                cancellation,
                apply,
            ),
            Self::Programme(programme) => {
                let candidate = mutation
                    .prepare_programme_topology(
                        binding.source().basis(),
                        programme.leg.image(),
                        programme.leg.runtime(),
                        &execution,
                    )
                    .map_err(|cause| Denial::Signal(Box::new(cause)))?;
                if candidate.source().definition().digest() != programme.leg.source() {
                    return Err(Denial::SourceBasisMismatch);
                }
                mutation
                    .begin_composite_programme_publication(
                        execution,
                        binding,
                        grant,
                        runtime_ctx,
                        cancellation,
                        candidate,
                    )
                    .map_err(|cause| Denial::Signal(Box::new(cause)))
            }
        }
    }
}
