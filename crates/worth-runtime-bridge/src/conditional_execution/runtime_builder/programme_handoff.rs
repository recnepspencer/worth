//! Prepare the successor projection on the original authored Signal source.
use super::{authored_readmission::finish, BridgeConditionalRuntimeBuilder};
use crate::conditional_execution::{
    authored_section::{
        branch_projection::{BranchPosture, BranchProjection},
        branch_registry::BranchSlot,
        readmission::{Installation, Program},
    },
    retention, BridgeAuthoredInstallationBindings, BridgeAuthoredReadmissionDenial,
    BridgeReadmittedAuthoredAssembly,
};
use std::{collections::BTreeMap, sync::Arc};
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_foundational::facade::DurableSignalBranchIdentity;
use worth_signal::facade::durability::{
    SignalDurableSourceDenial, SignalDurableTierVocabulary, SignalOwnerReadmissionDenial,
};

#[derive(Debug)]
pub enum BridgeAuthoredProgrammeHandoffDenial {
    SourceProfileMismatch,
    TransitionAdmission(worth_proof::HomeProgramTransitionAdmissionDenial),
    ChangedSignalProgram,
    PublicationAdvanced,
    BranchUnavailable,
    SignalSource(Box<SignalDurableSourceDenial>),
    SignalPublicationCatalog(Box<SignalOwnerReadmissionDenial>),
    SignalGate(Box<worth_signal::facade::durability::SignalAuthoredHomeStopDenial>),
    Readmission(Box<BridgeAuthoredReadmissionDenial>),
    Image(Box<worth_signal::facade::durability::SignalAuthoredImageDenial>),
    Request(worth_execution::WorkCeilingDenial),
    SizeLimit,
}
use BridgeAuthoredProgrammeHandoffDenial as Denial;

pub struct BridgePreparedAuthoredProgrammeHandoff {
    predecessor: Arc<Program>,
    successor: Arc<Program>,
    branches: Vec<(DurableSignalBranchIdentity, Arc<BranchProjection>)>,
    published: usize,
    _memory: Option<ExecutionMemoryReservation>,
}

impl BridgeReadmittedAuthoredAssembly {
    pub fn prepare_authored_programme_handoff(
        &self,
        builder: &BridgeConditionalRuntimeBuilder,
        bindings: &mut dyn BridgeAuthoredInstallationBindings,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<BridgePreparedAuthoredProgrammeHandoff, Denial> {
        if !builder.supports_authored_program() {
            return Err(readmission(
                BridgeAuthoredReadmissionDenial::UnsupportedProgramFamily,
            ));
        }
        let published = self.published_signal_advances()?;
        let predecessor = self.program();
        let successor = successor_program(builder, &predecessor, execution)?;
        let mut installation = Installation {
            program: Arc::clone(&successor),
            bindings,
            branches: BTreeMap::new(),
            refusal: None,
        };
        let source = self.signal.source_port();
        let branches = source.branches().map_err(signal_source)?;
        let bytes = branches
            .len()
            .checked_mul(std::mem::size_of::<(
                DurableSignalBranchIdentity,
                Arc<BranchProjection>,
            )>())
            .ok_or(Denial::SizeLimit)?;
        let memory = execution
            .reserve_retained_memory(bytes as u64)
            .map_err(Denial::Request)?;
        let mut projections = Vec::with_capacity(branches.len());
        for (branch, _) in branches {
            let descriptor = source.observe(branch).map_err(signal_source)?;
            let definition = self
                .signal
                .read_definition_source(&descriptor, execution)
                .map_err(|cause| Denial::SignalPublicationCatalog(Box::new(cause)))?;
            require_same_signal_image(builder, &definition, execution)?;
            let handle = source
                .readmit_descriptor(&descriptor)
                .map_err(signal_source)?;
            let (_contracts_memory, contracts) = self.handoff_contracts(branch, execution)?;
            if let Err(cause) = source.readmit_unchanged_authored_branch(
                &handle,
                &definition,
                &contracts,
                &mut installation,
                execution,
            ) {
                return Err(installation
                    .refusal
                    .take()
                    .map(readmission)
                    .unwrap_or_else(|| signal_source(cause)));
            }
            let prepared = installation
                .branches
                .remove(&branch)
                .ok_or(Denial::BranchUnavailable)?;
            let signal_branch = handle.basis().observation().branch_id().clone();
            projections.push((
                branch,
                finish(prepared, signal_branch, execution).map_err(readmission)?,
            ));
        }
        Ok(BridgePreparedAuthoredProgrammeHandoff {
            predecessor,
            successor,
            branches: projections,
            published,
            _memory: memory,
        })
    }

    fn handoff_contracts(
        &self,
        branch: DurableSignalBranchIdentity,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<
        (
            Option<ExecutionMemoryReservation>,
            Vec<worth_signal::facade::InstalledSignalConditionalContract>,
        ),
        Denial,
    > {
        let projection = self
            .branches
            .projection(branch)
            .map_err(|_| Denial::BranchUnavailable)?;
        let serving = projection
            .serving(branch)
            .map_err(|_| Denial::BranchUnavailable)?;
        let lowerings = serving
            .lowerings
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let bytes = lowerings
            .len()
            .checked_mul(std::mem::size_of::<
                worth_signal::facade::InstalledSignalConditionalContract,
            >())
            .ok_or(Denial::SizeLimit)?;
        let memory = execution
            .reserve_retained_memory(bytes as u64)
            .map_err(Denial::Request)?;
        let mut contracts = Vec::with_capacity(lowerings.len());
        contracts.extend(
            lowerings
                .values()
                .map(|lowering| lowering.signal_contract().clone()),
        );
        contracts.sort_unstable_by_key(|contract| {
            (contract.node().index(), contract.node().generation())
        });
        Ok((memory, contracts))
    }

    pub fn attach_authored_programme_handoff(
        &self,
        handoff: BridgePreparedAuthoredProgrammeHandoff,
        authority: &worth_proof::HomeProgramTransitionAuthority,
        installation: &worth_proof::AdmittedHomeProgramTransitionSuccessor<
            worth_foundational::facade::HomeProgramTransitionInstallationBinding,
        >,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        authority
            .admit_recorded_successor(installation)
            .map_err(Denial::TransitionAdmission)?;
        let _gate = self
            .signal
            .prepare_home_stop(execution)
            .map_err(|cause| Denial::SignalGate(Box::new(cause)))?;
        if self.published_signal_advances()? != handoff.published {
            return Err(Denial::PublicationAdvanced);
        }
        let mut program = self
            .program
            .try_write()
            .map_err(|_| Denial::BranchUnavailable)?;
        if !Arc::ptr_eq(&program, &handoff.predecessor) || Arc::strong_count(&program) != 2 {
            return Err(Denial::BranchUnavailable);
        }
        let mut slots = self
            .branches
            .slots
            .try_lock()
            .map_err(|_| Denial::BranchUnavailable)?;
        if slots.len() != handoff.branches.len() || handoff.branches.iter().any(|(branch, _)| {
            !matches!(slots.get(branch), Some(BranchSlot::Serving { projection, .. })
                if Arc::strong_count(projection) == 1 && projection.state.try_lock().is_ok_and(|state| matches!(state.posture, BranchPosture::Serving)))
        }) {
            return Err(Denial::BranchUnavailable);
        }
        for (branch, successor) in handoff.branches {
            let Some(BranchSlot::Serving { projection, .. }) = slots.get_mut(&branch) else {
                unreachable!("the locked registry just admitted every branch");
            };
            projection
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .retention
                .close();
            *projection = successor;
        }
        *program = handoff.successor;
        Ok(())
    }

    fn published_signal_advances(&self) -> Result<usize, Denial> {
        self.signal
            .published_advance_count()
            .map_err(|cause| Denial::SignalPublicationCatalog(Box::new(cause)))
    }
}

fn successor_program(
    builder: &BridgeConditionalRuntimeBuilder,
    predecessor: &Program,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<Arc<Program>, Denial> {
    let mut bridge = (*builder.runtime.bridge).clone();
    let incumbent = &predecessor.bridge;
    if !matches!(
        (&bridge.source_adapter, &incumbent.source_adapter),
        (Some(candidate), Some(current)) if Arc::ptr_eq(candidate, current)
    ) || bridge.authoritative_source_profile() != incumbent.authoritative_source_profile()
    {
        return Err(Denial::SourceProfileMismatch);
    }
    bridge.signal_runtime_key = incumbent.signal_runtime_key;
    bridge.signal_runtime_custody = incumbent.signal_runtime_custody.clone();
    bridge.signal_aspect_lowering_owner = incumbent.signal_aspect_lowering_owner.clone();
    bridge.diagnostics = bridge.diagnostics.for_authored_installation();
    bridge.semantic_dependency_registry = Default::default();
    bridge.correspondence_allocations = Default::default();
    let async_declarations = builder
        .runtime
        .async_declarations
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _memory = execution
        .reserve_retained_memory(
            retention::btree_charge::<
                Arc<str>,
                crate::conditional_execution::BridgeOwnedAsyncDeclarationDescription,
            >(async_declarations.len())
            .map_err(|_| Denial::SizeLimit)?,
        )
        .map_err(Denial::Request)?;
    let async_definitions = async_declarations
        .iter()
        .map(|(key, row)| (Arc::clone(key), row.source.description.clone()))
        .collect();
    // The retained programme carries its own allocation charge.
    let mut program = Program::new(
        bridge,
        builder.program_owner.binding(),
        async_definitions,
        builder.runtime.conditional_evaluation_budget,
        execution,
    )
    .map_err(readmission)?;
    Arc::get_mut(&mut program)
        .expect("the fresh program has one owner")
        ._async_memory = _memory;
    Ok(program)
}

fn require_same_signal_image(
    builder: &BridgeConditionalRuntimeBuilder,
    definition: &worth_signal::facade::durability::SignalDefinitionTransitionArtifact,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<(), Denial> {
    let runtime = builder.runtime.lock_signal_runtime();
    let graph = runtime.graph();
    let branch = definition.branch();
    let image = graph
        .capture_authored_image(execution, branch)
        .map_err(|cause| Denial::Image(Box::new(cause)))?;
    let vocabulary = SignalDurableTierVocabulary::declare([((), "bridge")])
        .map_err(|_| Denial::ChangedSignalProgram)?;
    let config = runtime
        .config()
        .capture_authored_image(graph, &vocabulary, branch, execution)
        .map_err(|cause| Denial::Image(Box::new(cause)))?;
    if image.as_bytes() != definition.image_bytes()
        || config.as_bytes() != definition.runtime_bytes()
    {
        return Err(Denial::ChangedSignalProgram);
    }
    Ok(())
}

fn signal_source(cause: SignalDurableSourceDenial) -> Denial {
    Denial::SignalSource(Box::new(cause))
}

fn readmission(cause: BridgeAuthoredReadmissionDenial) -> Denial {
    Denial::Readmission(Box::new(cause))
}
