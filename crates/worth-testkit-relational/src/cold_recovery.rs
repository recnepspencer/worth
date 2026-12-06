//! Real Native checkpoint recovery over immutable externally owned members.
use crate::aspect_storage::publications::{begin_main_transaction, release_test_commit_snapshot};
use crate::durable_medium::{
    immutable_members::ImmutableCheckpointMemberSource, TestDurableMedium,
};
use crate::durable_publication::{create_entity_outcome, durable_runtime, field_patch};
use sha2::{Digest, Sha256};
use std::sync::{atomic::AtomicBool, Arc};
use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    durability::{
        RecoveryVerificationMode, RelationalCheckpointArtifactPolicy, RelationalCheckpointMember,
        RelationalDurableCheckpointSource, RelationalDurableMemberLocator,
        RelationalDurableRecoverySource, RelationalNativeCheckpoint,
    },
    identity::EntityId,
    runtime::RelationalRuntime,
    transactions::{
        EntityMutationIntent, MutationIntent, UpdateEntityFieldsIntent, WorkerIntentBatch,
    },
};

pub struct ColdRecoveryFixture {
    pub runtime: RelationalRuntime,
    pub medium: Arc<TestDurableMedium>,
    pub source: Arc<ImmutableCheckpointMemberSource>,
    pub entity: EntityId,
}

pub fn update_entity(
    request: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    entity: EntityId,
    value: &str,
) {
    let mut transaction = begin_main_transaction(runtime);
    transaction
        .push_batch(
            WorkerIntentBatch::new(value).push(MutationIntent::Entity(
                EntityMutationIntent::UpdateFields(UpdateEntityFieldsIntent {
                    entity_id: entity,
                    fields: field_patch("name", "name", value).into(),
                }),
            )),
            request.allocation_policy(),
        )
        .unwrap();
    let committed = transaction.commit(request, runtime).unwrap();
    release_test_commit_snapshot(runtime, &committed);
}

/// Original unadmitted checkpoint and optional tail, over the actual producer medium.
pub struct ColdRecoverySourceFixture {
    pub input: RelationalDurableRecoverySource,
    pub medium: Arc<TestDurableMedium>,
    pub source: Arc<ImmutableCheckpointMemberSource>,
    pub entity: EntityId,
}

pub fn source_with_history(
    request: &ExecutionRequest<'_, '_>,
    updates: usize,
    with_tail: bool,
) -> ColdRecoverySourceFixture {
    source_with_profile(
        request,
        updates,
        with_tail,
        worth_relational::facade::config::RelationalRuntimeProfile::CertificationCore,
    )
}

pub fn source_with_profile(
    request: &ExecutionRequest<'_, '_>,
    updates: usize,
    with_tail: bool,
    profile: worth_relational::facade::config::RelationalRuntimeProfile,
) -> ColdRecoverySourceFixture {
    let medium = TestDurableMedium::new();
    let producer = worth_relational::facade::runtime::RelationalRuntimeApi::builder()
        .profile(profile)
        .schema_registry(crate::durable_publication::schema())
        .build_durable(medium.attachment())
        .unwrap();
    let created = create_entity_outcome(request, &producer, "member-before");
    let entity = crate::aspect_storage::publications::changed_entities(&created)[0];
    release_test_commit_snapshot(&producer, &created);
    for update in 0..updates {
        update_entity(
            request,
            &producer,
            entity,
            &format!("member-update-{update}"),
        );
    }
    capture_source(request, producer, medium, entity, with_tail)
}

/// Capture the real runtime and its caller-owned medium as one source recipe.
pub fn capture_source(
    request: &ExecutionRequest<'_, '_>,
    producer: RelationalRuntime,
    medium: Arc<TestDurableMedium>,
    entity: EntityId,
    with_tail: bool,
) -> ColdRecoverySourceFixture {
    let native = producer
        .durability_authority()
        .native_checkpoint_with_policy(
            request,
            request.allocation_policy(),
            RelationalCheckpointArtifactPolicy::ExternalMembers {
                current_members: &[],
                source: None,
            },
        )
        .unwrap();
    let covered = native.covered_position().unwrap();
    if with_tail {
        update_entity(request, &producer, entity, "member-after");
    }
    let artifacts = medium.committed_artifacts().unwrap();
    assert_eq!(
        artifacts.last().map(|artifact| artifact.position()),
        producer.history().latest_patch_stream_position(),
        "source recipe uses the actual producer's committed medium"
    );
    let source = immutable_source(&native, &medium);
    let checkpoint = RelationalDurableCheckpointSource::new(
        native.covered_position().unwrap(),
        native.covered_branch_transitions().unwrap(),
        native,
    );
    let tail = artifacts
        .into_iter()
        .filter(|artifact| artifact.position() > covered)
        .collect();
    let input =
        RelationalDurableRecoverySource::new(Some(checkpoint), tail, vec![], source.clone());
    ColdRecoverySourceFixture {
        input,
        medium,
        source,
        entity,
    }
}

pub fn recovered_with_history(
    request: &ExecutionRequest<'_, '_>,
    updates: usize,
) -> ColdRecoveryFixture {
    let ColdRecoverySourceFixture {
        input,
        medium,
        source,
        entity,
    } = source_with_history(request, updates, false);
    let runtime = recover_source(request, input, durable_runtime(&medium));
    ColdRecoveryFixture {
        runtime,
        medium,
        source,
        entity,
    }
}

/// External cold source built strictly from the members owned by a captured
/// `RelationalNativeCheckpoint` (for standalone capture/restore test fixtures).
pub fn members_source(
    checkpoint: &RelationalNativeCheckpoint,
) -> Arc<ImmutableCheckpointMemberSource> {
    Arc::new(ImmutableCheckpointMemberSource {
        members: checkpoint
            .members()
            .iter()
            .map(|member| match member {
                RelationalCheckpointMember::New { locator, bytes } => (*locator, bytes.clone()),
                RelationalCheckpointMember::Carried { .. }
                | RelationalCheckpointMember::Placed { .. } => {
                    panic!("standalone external capture owns all of its members")
                }
            })
            .collect(),
        commits: Default::default(),
        canonical_members: Default::default(),
        damaged: AtomicBool::new(false),
        reads: Default::default(),
        canonical_member_reads: Default::default(),
        journal_reads: Default::default(),
        member_reads: Default::default(),
        paged_reads: Default::default(),
        commit_page_reads: Default::default(),
        naming_page_reads: Default::default(),
        commit_reads: Default::default(),
        commits_damaged: Default::default(),
        failed_member: Default::default(),
        failures: Default::default(),
    })
}

/// Capture a standalone external-member checkpoint and its member-backed cold source.
pub fn capture_external_checkpoint(
    request: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
) -> (
    RelationalNativeCheckpoint,
    Arc<ImmutableCheckpointMemberSource>,
) {
    let checkpoint = runtime
        .durability_authority()
        .native_checkpoint_with_policy(
            request,
            request.allocation_policy(),
            RelationalCheckpointArtifactPolicy::ExternalMembers {
                current_members: &[],
                source: None,
            },
        )
        .expect("external native checkpoint capture");
    let source = members_source(&checkpoint);
    (checkpoint, source)
}

/// Capture an external-member checkpoint carrying unchanged members from `prior`.
pub fn capture_external_carrying(
    request: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    prior: &Arc<ImmutableCheckpointMemberSource>,
) -> (
    RelationalNativeCheckpoint,
    Arc<ImmutableCheckpointMemberSource>,
) {
    let current_members: Vec<_> = prior.members.keys().copied().collect();
    let checkpoint = runtime
        .durability_authority()
        .native_checkpoint_with_policy(
            request,
            request.allocation_policy(),
            RelationalCheckpointArtifactPolicy::ExternalMembers {
                current_members: &current_members,
                source: Some(prior.clone()),
            },
        )
        .expect("carrying external native checkpoint capture");
    let mut members = prior.members.clone();
    for member in checkpoint.members() {
        if let RelationalCheckpointMember::New { locator, bytes } = member {
            members.insert(*locator, bytes.clone());
        }
    }
    let source = Arc::new(ImmutableCheckpointMemberSource {
        members,
        commits: prior.commits.clone(),
        canonical_members: prior.canonical_members.clone(),
        damaged: AtomicBool::new(false),
        reads: Default::default(),
        canonical_member_reads: Default::default(),
        journal_reads: Default::default(),
        member_reads: Default::default(),
        paged_reads: Default::default(),
        commit_page_reads: Default::default(),
        naming_page_reads: Default::default(),
        commit_reads: Default::default(),
        commits_damaged: Default::default(),
        failed_member: Default::default(),
        failures: Default::default(),
    });
    (checkpoint, source)
}

/// The checkpoint members and canonical artifacts actually committed by its medium.
pub fn immutable_source(
    checkpoint: &RelationalNativeCheckpoint,
    medium: &TestDurableMedium,
) -> Arc<ImmutableCheckpointMemberSource> {
    let artifacts = medium.committed_artifacts().unwrap();
    Arc::new(ImmutableCheckpointMemberSource {
        members: checkpoint
            .members()
            .iter()
            .map(|member| match member {
                RelationalCheckpointMember::New { locator, bytes } => (*locator, bytes.clone()),
                RelationalCheckpointMember::Carried { .. }
                | RelationalCheckpointMember::Placed { .. } => panic!("first capture owns members"),
            })
            .collect(),
        commits: artifacts
            .iter()
            .map(|artifact| (artifact.position(), artifact.as_bytes().to_vec()))
            .collect(),
        canonical_members: artifacts
            .iter()
            .map(|artifact| {
                (
                    RelationalDurableMemberLocator {
                        sha256: Sha256::digest(artifact.as_bytes()).into(),
                        length: artifact.as_bytes().len() as u64,
                    },
                    artifact.position(),
                )
            })
            .collect(),
        damaged: AtomicBool::new(false),
        reads: Default::default(),
        canonical_member_reads: Default::default(),
        journal_reads: Default::default(),
        member_reads: Default::default(),
        paged_reads: Default::default(),
        commit_page_reads: Default::default(),
        naming_page_reads: Default::default(),
        commit_reads: Default::default(),
        commits_damaged: Default::default(),
        failed_member: Default::default(),
        failures: Default::default(),
    })
}

/// Recover `runtime` from exactly this checkpoint and source, with no tail.
pub fn recover(
    request: &ExecutionRequest<'_, '_>,
    checkpoint: RelationalNativeCheckpoint,
    source: Arc<ImmutableCheckpointMemberSource>,
    runtime: RelationalRuntime,
) -> RelationalRuntime {
    let input = RelationalDurableRecoverySource::new(
        Some(RelationalDurableCheckpointSource::new(
            checkpoint.covered_position().unwrap(),
            checkpoint.covered_branch_transitions().unwrap(),
            checkpoint,
        )),
        vec![],
        vec![],
        source,
    );
    recover_source(request, input, runtime)
}

fn recover_source(
    request: &ExecutionRequest<'_, '_>,
    input: RelationalDurableRecoverySource,
    mut runtime: RelationalRuntime,
) -> RelationalRuntime {
    let plan = runtime
        .durability()
        .recovery_plan_from_source(
            request,
            input,
            RecoveryVerificationMode::NormalRecoveryVerification,
        )
        .unwrap();
    runtime
        .durability_recovery()
        .recover(request, plan)
        .unwrap();
    runtime
}
