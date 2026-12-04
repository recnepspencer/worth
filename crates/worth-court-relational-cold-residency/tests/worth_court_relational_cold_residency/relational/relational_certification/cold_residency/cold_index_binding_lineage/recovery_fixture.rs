//! Observe checkpoint admission and region reads on the three recovery paths.
use super::*;
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Verdicts {
    pub(super) hot: bool,
    pub(super) cold: bool,
    pub(super) carry: bool,
    pub(super) cold_region_reads: usize,
    pub(super) carry_region_reads: usize,
}

pub(super) fn assert_binding_survives_reclose(
    execution: &ExecutionRequest<'_, '_>,
    producer: &RelationalRuntime,
    branch: &BranchId,
    generation: &DerivedIndexGeneration,
) -> Verdicts {
    let (checkpoint, source) = capture_external_checkpoint(execution, producer);
    let hot = reopen_eager(execution, &checkpoint, members_source(&checkpoint)).unwrap();
    let (_, hot_basis) = hot
        .observe_branch(&hot.branch_identity(branch).unwrap())
        .unwrap();
    let hot_selection = hot
        .index_access()
        .read_published_generation_for_observation(
            execution,
            generation.index_id,
            &hot_basis.observation(),
        )
        .unwrap();
    assert_eq!(hot_selection.as_deref(), Some(generation));
    let runtime = reopen(execution, &checkpoint, source.clone());
    let cold_selection =
        read_selection(execution, &runtime, &source, branch, generation.index_id).unwrap();
    assert_eq!(cold_selection.as_deref(), Some(generation));

    let cold_source = members_source(&checkpoint);
    let cold = reopen(execution, &checkpoint, cold_source.clone());
    let (carried, carry_source) = capture_external_carrying(execution, &cold, &cold_source);
    assert_no_region_reads(&cold_source);
    let receiver = reopen(execution, &carried, carry_source.clone());
    let selection = read_selection(
        execution,
        &receiver,
        &carry_source,
        branch,
        generation.index_id,
    );
    let carried_selection = selection.unwrap();
    assert_eq!(carried_selection.as_deref(), Some(generation));
    Verdicts {
        hot: hot_selection.is_some(),
        cold: cold_selection.is_some(),
        carry: carried_selection.is_some(),
        cold_region_reads: region_reads(&source),
        carry_region_reads: region_reads(&cold_source),
    }
}

pub(super) fn assert_binding_rejected(
    execution: &ExecutionRequest<'_, '_>,
    producer: &RelationalRuntime,
    lawful: &DerivedIndexGeneration,
    foreign: &DerivedIndexGeneration,
) -> Verdicts {
    assert_ne!(
        foreign.applicability.branch_id,
        lawful.applicability.branch_id
    );
    assert_eq!(foreign.index_id, lawful.index_id);
    assert_eq!(
        foreign.applicability.schema_version,
        lawful.applicability.schema_version
    );
    assert!(foreign.applicability.version_id <= lawful.applicability.version_id);

    let (checkpoint, source) = capture_external_checkpoint(execution, producer);
    let runtime = reopen(execution, &checkpoint, source.clone());
    let branch = &lawful.applicability.branch_id;
    let admitted = read_selection(execution, &runtime, &source, branch, lawful.index_id).unwrap();
    assert_eq!(admitted.as_deref(), Some(lawful));

    let (malformed, source) = rebind_checkpoint(&checkpoint, lawful, foreign);
    let hot = reopen_eager(execution, &malformed, source.clone());
    let hot_admitted = hot.is_ok();
    let Err(RelationalRecoveryStop::Durability(denial)) = hot else {
        panic!("hot reconstruction must refuse the checkpoint binding");
    };
    assert!(
        denial.detail.contains("foreign branch stream")
            || denial.detail.contains("fork-source lineage"),
        "hot must refuse the binding for lineage: {denial:?}"
    );
    source.member_reads.lock().unwrap().clear();

    let cold = reopen(execution, &malformed, source.clone());
    let current_members: Vec<_> = source.members.keys().copied().collect();
    let carry = cold.durability_authority().native_checkpoint_with_policy(
        execution,
        execution.allocation_policy(),
        RelationalCheckpointArtifactPolicy::ExternalMembers {
            current_members: &current_members,
            source: Some(source.clone()),
        },
    );
    let carry_admitted = carry.is_ok();
    let Err(
        worth_relational::facade::durability::RelationalNativeCheckpointCaptureDenial::Durability(
            carry_denial,
        ),
    ) = carry
    else {
        panic!("recapture must refuse an index binding before transport: {carry:?}");
    };
    assert!(
        carry_denial.detail.contains("foreign branch stream")
            || carry_denial.detail.contains("fork-source lineage"),
        "{carry_denial:?}"
    );
    assert_no_region_reads(&source);
    let carry_reads = region_reads(&source);
    source.member_reads.lock().unwrap().clear();

    let runtime = reopen(execution, &malformed, source.clone());
    let read = read_selection(execution, &runtime, &source, branch, lawful.index_id);
    let cold_admitted = read.is_ok();
    let denial = read.unwrap_err();
    assert!(
        matches!(
            denial,
            RelationalExecutionDenialCause::StorageUnavailable(failure)
                if failure.cause == RelationalStorageUnavailableCause::Damaged
        ),
        "{denial:?}"
    );
    Verdicts {
        hot: hot_admitted,
        cold: cold_admitted,
        carry: carry_admitted,
        cold_region_reads: region_reads(&source),
        carry_region_reads: carry_reads,
    }
}

pub(super) fn reopen_eager(
    execution: &ExecutionRequest<'_, '_>,
    selected: &RelationalNativeCheckpoint,
    source: Arc<ImmutableCheckpointMemberSource>,
) -> Result<RelationalRuntime, RelationalRecoveryStop> {
    let mut runtime = memory_runtime();
    runtime
        .durability_recovery()
        .restore_expanded_checkpoint_for_test(execution, selected, source, false)?;
    Ok(runtime)
}

fn reopen(
    execution: &ExecutionRequest<'_, '_>,
    checkpoint: &RelationalNativeCheckpoint,
    source: Arc<ImmutableCheckpointMemberSource>,
) -> RelationalRuntime {
    let mut runtime = memory_runtime();
    runtime
        .durability_recovery()
        .restore_native_checkpoint(execution, checkpoint, source.clone())
        .unwrap();
    let member = runtime.observe_carried_index_checkpoint_image().unwrap();
    assert!(!source.member_reads.lock().unwrap().contains(&member));
    runtime
}

fn read_selection(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    source: &ImmutableCheckpointMemberSource,
    branch: &BranchId,
    index: DerivedIndexId,
) -> Result<Option<Arc<DerivedIndexGeneration>>, RelationalExecutionDenialCause> {
    let member = runtime.observe_carried_index_checkpoint_image().unwrap();
    let identity = runtime.branch_identity(branch).unwrap();
    let (_, basis) = runtime.observe_branch(&identity).unwrap();
    assert!(!source.member_reads.lock().unwrap().contains(&member));
    let observed = runtime
        .index_access()
        .read_published_generation_for_observation(execution, index, &basis.observation());
    assert!(source.member_reads.lock().unwrap().contains(&member));
    assert_no_region_reads(source);
    observed
}

fn assert_no_region_reads(source: &ImmutableCheckpointMemberSource) {
    assert_eq!(
        region_reads(source),
        0,
        "index admission must leave cold region pages unread"
    );
}

pub(super) fn region_reads(source: &ImmutableCheckpointMemberSource) -> usize {
    source
        .member_reads
        .lock()
        .unwrap()
        .iter()
        .filter(|locator| {
            source.members[locator]
                .bytes()
                .starts_with(b"WORTH-REL-REG11\n")
        })
        .count()
}
