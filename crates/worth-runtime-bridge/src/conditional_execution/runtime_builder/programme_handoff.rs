//! Prepare the successor projection on the original authored Signal source.
use super::{authored_readmission::finish, BridgeConditionalRuntimeBuilder};
use crate::conditional_execution::{
    authored_section::{
        branch_projection::{BranchPosture, BranchProjection},
        branch_registry::BranchSlot,
        readmission::{Installation, Program},
    },
    retention, BridgeAuthoredInstallationBindings, BridgeAuthoredReadmissionDenial,
    BridgePlannedProgrammeLeg, BridgeReadmittedAuthoredAssembly,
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
    Programme(Box<crate::conditional_execution::BridgeDurableDefinitionPublicationDenial>),
    TierVocabulary,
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
    topology: Option<BridgePlannedProgrammeLeg>,
    publication: Option<crate::conditional_execution::BridgePreparedAuthoredSignalLeg>,
    program_digest: [u8; 32],
    _memory: Option<ExecutionMemoryReservation>,
}

impl BridgePreparedAuthoredProgrammeHandoff {
    pub fn topology(&self) -> Option<&BridgePlannedProgrammeLeg> {
        self.topology.as_ref()
    }
    pub fn take_publication(
        &mut self,
    ) -> Option<crate::conditional_execution::BridgePreparedAuthoredSignalLeg> {
        self.publication.take()
    }
    pub fn program_digest(&self) -> [u8; 32] {
        self.program_digest
    }
}

impl BridgeReadmittedAuthoredAssembly {
    pub fn prepare_authored_programme_handoff(
        &self,
        builder: &BridgeConditionalRuntimeBuilder,
        bindings: &mut dyn BridgeAuthoredInstallationBindings,
        target: &worth_signal::facade::branch::AdmittedSignalBranchBasis,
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
        let mut publication = None;
        let target_branch = DurableSignalBranchIdentity::from_recorded(
            self.signal.binding().owner(),
            target.branch_id().0,
        );
        let order = self.successor_slot_order(builder, target_branch)?;
        let (target_graph, target_runtime) =
            capture_programme_images(builder, target_branch, &order, execution)?;
        let program_digest = crate::canonical_digest::canonical_digest_parts([
            target_graph.as_bytes(),
            target_runtime.as_bytes(),
        ])
        .into_bytes();
        for (branch, _) in branches {
            let descriptor = source.observe(branch).map_err(signal_source)?;
            let definition = self
                .signal
                .read_definition_source(&descriptor, execution)
                .map_err(|cause| Denial::SignalPublicationCatalog(Box::new(cause)))?;
            let candidate = if branch == target_branch
                && definition.materialized_topology().is_none_or(|topology| {
                    target_graph.as_bytes() != topology.graph().as_bytes()
                        || target_runtime.as_bytes() != topology.runtime().as_bytes()
                }) {
                let leg = BridgePlannedProgrammeLeg::capture(
                    execution,
                    definition.digest(),
                    target_graph.clone(),
                    target_runtime.clone(),
                )
                .map_err(|cause| readmission(BridgeAuthoredReadmissionDenial::section(cause)))?;
                let candidate = self
                    .prepare_programme_publication(execution, &leg, target)
                    .map_err(|cause| Denial::Programme(Box::new(cause)))?;
                Some(candidate)
            } else {
                None
            };
            let handle = source
                .readmit_descriptor(&descriptor)
                .map_err(signal_source)?;
            let (_contracts_memory, contracts) = self.handoff_contracts(branch, execution)?;
            let readmitted = match candidate.as_ref() {
                Some(candidate) => candidate.candidate().readmit_projection(
                    &definition,
                    &contracts,
                    &mut installation,
                    execution,
                ),
                None => source.readmit_unchanged_authored_branch(
                    &handle,
                    &definition,
                    &contracts,
                    &mut installation,
                    execution,
                ),
            };
            if let Err(cause) = readmitted {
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
            if let Some(candidate) = candidate {
                publication = Some(candidate);
            }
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
            topology: publication
                .as_ref()
                .map(|candidate| candidate.recorded().clone()),
            publication: publication
                .map(crate::conditional_execution::BridgePreparedAuthoredSignalLeg::Programme),
            program_digest,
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
        if let Some(topology) = &handoff.topology {
            let descriptor = self
                .signal
                .source_port()
                .observe(topology.image().branch())
                .map_err(signal_source)?;
            let definition = self
                .signal
                .read_definition_source(&descriptor, execution)
                .map_err(|cause| Denial::SignalPublicationCatalog(Box::new(cause)))?;
            if !topology.selects(&definition) {
                return Err(Denial::PublicationAdvanced);
            }
        }
        let _gate = self
            .signal
            .prepare_home_stop(execution)
            .map_err(|cause| Denial::SignalGate(Box::new(cause)))?;
        let expected_advances = handoff
            .published
            .checked_add(usize::from(handoff.topology.is_some()))
            .ok_or(Denial::SizeLimit)?;
        if self.published_signal_advances()? != expected_advances {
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

fn capture_programme_images(
    builder: &BridgeConditionalRuntimeBuilder,
    branch: DurableSignalBranchIdentity,
    order: &BTreeMap<worth_signal::facade::NodeId, worth_signal::facade::NodeId>,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<
    (
        worth_signal::facade::durability::SignalAuthoredImage,
        worth_signal::facade::durability::SignalRuntimeAuthoredImage,
    ),
    Denial,
> {
    let vocabulary = SignalDurableTierVocabulary::declare([((), "bridge")])
        .map_err(|_| Denial::TierVocabulary)?;
    builder
        .runtime
        .lock_signal_runtime()
        .capture_programme_images(execution, branch, &vocabulary, order)
        .map_err(|cause| Denial::Image(Box::new(cause)))
}

fn signal_source(cause: SignalDurableSourceDenial) -> Denial {
    Denial::SignalSource(Box::new(cause))
}

fn readmission(cause: BridgeAuthoredReadmissionDenial) -> Denial {
    Denial::Readmission(Box::new(cause))
}
