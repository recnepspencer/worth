use std::num::{NonZeroU64, NonZeroUsize};
use std::sync::Arc;

use worth_execution::{
    CancellationToken, ExecutionImmutableBytes, ExecutionRequest, SerialMemoryBudget, SerialRequest,
};
use worth_foundational::facade::{
    DurableSignalBranchIdentity, DurableSignalGeneration, DurableSignalOwnerIdentity, EntityId,
    HomeIdentity, PartitionId, SignalDefinitionTransitionReference, SignalDurableJournal,
    SignalOwnerSlotIdentity,
};

use super::{
    admit_publication, PreparedSignalOwnerEffect, SignalCommittedBranchAdvance,
    SignalCommittedOwnerEffect, SignalPreparedDurableAdvance,
};
use crate::branch::owner_services::{
    InstalledSignalObservedChannel, SignalBranchCellState, SignalObservedValue,
    SignalOwnerCancellationSource,
};
use crate::data::graph::SignalGraph;
use crate::data::temporal::{ClockAdvanceRequest, ClockDomain, ClockTick, TemporalDuration};
use crate::durability::{
    publication_binding::admit_definition,
    readmission::{PreparedSignalDefinitionLocation, SignalDefinitionSourceRecord},
    SignalAuthoredBranchChange, SignalBranchAdvanceArtifact, SignalBridgeAuthoredSection,
    SignalDefinitionTransitionArtifact, SignalDurableBranchDescriptor, SignalDurableTierVocabulary,
    SignalProgrammeInstallation, SignalPublicationCompletion, SignalRecordedIdentityContribution,
    SignalRecordedSourcePoint,
};
use crate::logic::transaction::{SignalRuntime, SignalRuntimeConfig};
use crate::state::SignalBranchHandle;
use worth_proof::DurablyCommitted;

fn record_definition(
    execution: &ExecutionRequest<'_, '_>,
    graph: &SignalGraph,
    branch: DurableSignalBranchIdentity,
    identities: &mut SignalRecordedIdentityContribution,
    predecessor: Option<SignalDefinitionTransitionReference>,
) -> Arc<SignalDefinitionSourceRecord> {
    let graph_image = graph.capture_authored_image(execution, branch).unwrap();
    let config = SignalRuntimeConfig::new()
        .capture_authored_image(
            graph,
            &SignalDurableTierVocabulary::declare([((), "base")]).unwrap(),
            branch,
            execution,
        )
        .unwrap();
    let bridge = SignalBridgeAuthoredSection::from_bridge_bytes(
        ExecutionImmutableBytes::from_external_bytes(Arc::new(Box::new([]))),
    )
    .unwrap();
    let definition = SignalDefinitionTransitionArtifact::capture(
        execution,
        identities.issue_definition().unwrap(),
        branch,
        predecessor,
        &graph_image,
        &config,
        &[],
        &bridge,
    )
    .unwrap();
    let custody = PreparedSignalDefinitionLocation::prepare(
        &definition,
        identities.observe_graph(branch, graph, execution).unwrap(),
        execution,
    )
    .unwrap();
    let completion = SignalPublicationCompletion::committed(
        SignalDurableJournal::Definitions,
        NonZeroU64::new(definition.identity().ordinal()).unwrap(),
        definition.digest(),
    );
    SignalDefinitionSourceRecord::from_committed(
        admit_definition(definition, completion).unwrap(),
        custody,
    )
}

#[test]
fn programme_cutover_discards_key_slots_and_ordinary_advance_keeps_them() {
    let mut graph = SignalGraph::new();
    let channel = InstalledSignalObservedChannel::install(
        &mut graph,
        NonZeroUsize::MIN,
        TemporalDuration::temporal_duration(5).unwrap(),
    );
    let mut runtime = SignalRuntime::<(), (), (), (), ()>::build_for::<()>(graph);
    let branch = runtime.current_branch();
    let selected = runtime.observe_signal_branch_basis(branch.clone()).unwrap();
    let funding = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(8 << 20)),
        CancellationToken::new(),
        None,
    );
    let execution = ExecutionRequest::serial(&funding);
    let (mut identities, initial, source) = initial_source(&execution, runtime.graph(), &branch);

    let (basis, mutation, _) = runtime.owner_port_slots().unwrap();
    let reference = basis.issue_managed_branch_reference(&selected).unwrap();
    let owner = mutation.upgrade_owner().unwrap();
    let admission = owner.admit().unwrap();
    let cell = owner.lookup_cell(&admission, branch.id).unwrap();
    cell.with_state(&admission, |state, _| {
        state.install_durable_coordinates(source);
    })
    .unwrap();
    let sample_clock = || {
        Some(ClockAdvanceRequest::new(
            ClockDomain::MonotonicExecution,
            ClockTick::new(0),
        ))
    };
    let first = EntityId::new(PartitionId::new(0), 1, 0);
    let second = EntityId::new(PartitionId::new(0), 2, 0);
    mutation
        .publish_observed(
            &execution,
            &selected,
            &channel,
            first,
            17_u64,
            &sample_clock,
        )
        .unwrap()
        .unwrap();

    let mut selected = selected;
    let cancellation = SignalOwnerCancellationSource::new().token();
    for replace_programme in [false, true] {
        let (programme, definition) = if replace_programme {
            cell.with_state(&admission, |state, _| {
                let (programme, definition) =
                    replacement_programme(&execution, state, &mut identities, &initial);
                (Some(programme), definition)
            })
            .unwrap()
        } else {
            (None, Arc::clone(&initial))
        };
        let prepared = cell
            .prepare_durable_advance::<(), (), _>(
                &owner,
                &admission,
                execution,
                &selected,
                &mut (),
                &cancellation,
                initial.node_issuance().clone(),
                None,
                programme,
                |_| Ok(()),
            )
            .unwrap();
        let committed = bind_advance(&execution, &mut identities, prepared, definition);
        cell.commit_durable_advance(&admission, committed);
        selected = basis.observe_current(&reference).unwrap();
        let expected = if replace_programme {
            SignalObservedValue::Absent
        } else {
            SignalObservedValue::Fresh {
                value: 17_u64,
                observed_at: ClockTick::new(0),
            }
        };
        assert_eq!(
            basis
                .capture_observed(&selected, &channel, first)
                .unwrap()
                .copy_value(),
            Some(expected)
        );
    }
    mutation
        .publish_observed(
            &execution,
            &selected,
            &channel,
            second,
            23_u64,
            &sample_clock,
        )
        .unwrap()
        .expect("the old key cannot hold the only slot after cutover");
}

fn initial_source(
    execution: &ExecutionRequest<'_, '_>,
    graph: &SignalGraph,
    branch: &SignalBranchHandle,
) -> (
    SignalRecordedIdentityContribution,
    Arc<SignalDefinitionSourceRecord>,
    SignalRecordedSourcePoint,
) {
    let recorded_owner = DurableSignalOwnerIdentity::from_recorded(
        HomeIdentity::from_observed_bytes([1; 16]).unwrap(),
        SignalOwnerSlotIdentity::from_recorded(1),
    );
    let recorded_branch = DurableSignalBranchIdentity::from_recorded(recorded_owner, branch.id.0);
    let mut identities = SignalRecordedIdentityContribution::empty(recorded_owner);
    let initial = record_definition(execution, graph, recorded_branch, &mut identities, None);
    let (advance, admission_id) = identities.issue_advance_and_admission().unwrap();
    let source = SignalBranchAdvanceArtifact::capture(
        execution,
        advance,
        SignalDurableBranchDescriptor::from_recorded(
            DurableSignalGeneration::from_recorded(
                identities.issue_fork_cell(recorded_branch).unwrap(),
                0,
            ),
            None,
            admission_id,
            initial.reference(),
        )
        .unwrap(),
        None,
        SignalAuthoredBranchChange::Created {
            name: branch.name.clone(),
            parent: None,
        },
    )
    .unwrap();

    let point = SignalRecordedSourcePoint::original(&source, NonZeroU64::MIN);
    (identities, initial, point)
}

fn replacement_programme(
    execution: &ExecutionRequest<'_, '_>,
    state: &SignalBranchCellState<(), (), ()>,
    identities: &mut SignalRecordedIdentityContribution,
    initial: &SignalDefinitionSourceRecord,
) -> (
    Box<SignalProgrammeInstallation<()>>,
    Arc<SignalDefinitionSourceRecord>,
) {
    let source = state.durable_descriptor().unwrap().unwrap();
    let branch = source.branch();
    let graph = state.state().graph();
    let image = graph.capture_authored_image(execution, branch).unwrap();
    let replacement = graph
        .prepare_programme_successor(execution, &image, initial.node_issuance().clone())
        .unwrap();
    let definition = record_definition(
        execution,
        &replacement,
        branch,
        identities,
        Some(initial.reference()),
    );
    (
        Box::new(SignalProgrammeInstallation {
            source,
            graph: replacement,
            config: SignalRuntimeConfig::new(),
        }),
        definition,
    )
}

fn bind_advance(
    execution: &ExecutionRequest<'_, '_>,
    identities: &mut SignalRecordedIdentityContribution,
    prepared: SignalPreparedDurableAdvance<(), (), ()>,
    definition: Arc<SignalDefinitionSourceRecord>,
) -> DurablyCommitted<SignalCommittedBranchAdvance<(), (), ()>> {
    let (advance, admission_id) = identities.issue_advance_and_admission().unwrap();
    let artifact = SignalBranchAdvanceArtifact::capture(
        execution,
        advance,
        SignalDurableBranchDescriptor::from_recorded(
            DurableSignalGeneration::from_recorded(
                prepared.predecessor.cell(),
                prepared.generation,
            ),
            None,
            admission_id,
            definition.reference(),
        )
        .unwrap(),
        None,
        SignalAuthoredBranchChange::Advanced,
    )
    .unwrap();
    let completion = SignalPublicationCompletion::committed(
        SignalDurableJournal::Advances,
        NonZeroU64::new(advance.ordinal()).unwrap(),
        artifact.digest(),
    );
    let Ok(SignalCommittedOwnerEffect::Advanced(committed)) = admit_publication(
        PreparedSignalOwnerEffect::Advanced(Box::new(prepared)),
        artifact,
        definition,
        completion,
    ) else {
        panic!("the matching medium completion admits its prepared advance");
    };
    committed
}
