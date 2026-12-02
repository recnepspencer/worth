//! The settlement reopens from only the medium's original journal or checkpoint.
use super::*;
use worth_relational::facade::durability::{RecoveryCoverage, RecoveryVerificationMode};
use worth_testkit_relational::durable_medium::TestDurableMedium;

#[test]
fn a_reopened_settlement_keeps_every_output_anchored_at_its_commit() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let medium = TestDurableMedium::new();
    let world = World::with_durable_medium(execution, medium.attachment());
    let settled = Settled::from_world(execution, world);
    let proposal = settled
        .settle(execution, atomic::writers(&settled))
        .unwrap();
    let result = settled.world.publish(execution, proposal);
    let commit = result.semantic_result().receipt().commit_id;
    release_test_commit_snapshot(&settled.world.runtime, &result);

    let (reopened, installed, coverage) = reopen(execution, &settled, &medium);
    assert!(coverage.checkpoint_covered_position.is_none());
    assert!(coverage.replayed_tail_commits > 0);
    assert_current(execution, &settled, &reopened, &installed, commit);
    assert_corrupt_publication_refused(execution, &medium, commit);
    assert_resealed_untouched_source_refused(execution, &settled, &medium, commit);

    super::super::super::durable_publication::branch_history_recovery::checkpoint(
        execution,
        &settled.world.runtime,
        &medium,
    );
    let (reopened, installed, coverage) = reopen(execution, &settled, &medium);
    assert!(coverage.checkpoint_covered_position.is_some());
    assert_eq!(coverage.replayed_tail_commits, 0);
    assert_current(execution, &settled, &reopened, &installed, commit);
}

#[test]
fn a_producer_revalidation_stays_outside_the_authored_wal_body() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let medium = TestDurableMedium::new();
    let world = World::with_durable_medium(execution, medium.attachment());
    let settled = Settled::from_world(execution, world);
    let mut writers = atomic::writers(&settled);
    writers[0] = Writer::BirthRevalidating {
        source: settled.carried[0],
        key: "output-a",
        target: settled.world.carrier,
    };
    let result = settled
        .world
        .publish(execution, settled.settle(execution, writers).unwrap());
    let commit = result.semantic_result().receipt().commit_id;
    release_test_commit_snapshot(&settled.world.runtime, &result);

    let original = medium
        .committed_artifacts()
        .unwrap()
        .into_iter()
        .find(|artifact| artifact.commit_id() == commit)
        .unwrap();
    let bytes = crate::canonical_commit_frame::logical_frame(original.as_bytes());
    use crate::messagepack_value_spans::field;
    let canonical = field(&bytes[66..], "canonical");
    let event = field(canonical, "coupled_authored_publication");
    let settlement = field(field(event, "sources"), "Settlement");
    let positions: Vec<u64> = rmp_serde::from_slice(field(settlement, "body_commands")).unwrap();
    let intents: Vec<MutationIntent> =
        rmp_serde::from_slice(field(field(canonical, "merged_plan"), "merged_intents")).unwrap();
    let revalidation = intents
        .iter()
        .position(|intent| {
            matches!(intent, MutationIntent::Entity(EntityMutationIntent::Revalidate(check))
            if check.entity_id == settled.world.carrier)
        })
        .expect("the producer's revalidation is in the WAL") as u64;
    assert!(!positions.contains(&revalidation));

    let (reopened, installed, coverage) = reopen(execution, &settled, &medium);
    assert!(coverage.replayed_tail_commits > 0);
    assert_current(execution, &settled, &reopened, &installed, commit);
}

#[test]
fn replay_refuses_a_resealed_omission_of_an_authored_write_without_a_producer() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let medium = TestDurableMedium::new();
    let world = World::with_durable_medium(execution, medium.attachment());
    let settled = Settled::from_world(execution, world);
    let proposal = settled
        .settle(
            execution,
            atomic::writers(&settled).into_iter().take(2).collect(),
        )
        .unwrap();
    let result = settled.world.publish(execution, proposal);
    let commit = result.semantic_result().receipt().commit_id;
    assert_eq!(
        result
            .required_output_publications(&settled.world.installed, execution)
            .count(),
        2
    );
    release_test_commit_snapshot(&settled.world.runtime, &result);
    let (_, _, coverage) = reopen(execution, &settled, &medium);
    assert!(coverage.replayed_tail_commits > 0);

    let original = medium
        .committed_artifacts()
        .unwrap()
        .into_iter()
        .find(|artifact| artifact.commit_id() == commit)
        .unwrap();
    let mut bytes = crate::canonical_commit_frame::logical_frame(original.as_bytes());
    for name in ["sources", "body_commands"] {
        let wire = &bytes[66..];
        let canonical = crate::messagepack_value_spans::field(wire, "canonical");
        let event =
            crate::messagepack_value_spans::field(canonical, "coupled_authored_publication");
        let settlement = crate::messagepack_value_spans::field(
            crate::messagepack_value_spans::field(event, "sources"),
            "Settlement",
        );
        let field = crate::messagepack_value_spans::field(settlement, name);
        let replacement = if name == "sources" {
            let mut values: Vec<EntityId> = rmp_serde::from_slice(field).unwrap();
            values.remove(values.binary_search(&settled.world.source).unwrap());
            rmp_serde::to_vec_named(&values).unwrap()
        } else {
            let mut values: Vec<u64> = rmp_serde::from_slice(field).unwrap();
            // Decode the real plan to find the omitted authored command by its target.
            let plan = crate::messagepack_value_spans::field(canonical, "merged_plan");
            let intents = crate::messagepack_value_spans::field(plan, "merged_intents");
            let intents: Vec<MutationIntent> = rmp_serde::from_slice(intents).unwrap();
            let position = intents
                .iter()
                .position(|intent| {
                    matches!(intent,
                        MutationIntent::Entity(EntityMutationIntent::UpdateFields(change))
                            if change.entity_id == settled.world.source
                    )
                })
                .unwrap() as u64;
            values.remove(values.binary_search(&position).unwrap());
            rmp_serde::to_vec_named(&values).unwrap()
        };
        let offset = field.as_ptr() as usize - bytes.as_ptr() as usize;
        let end = offset + field.len();
        bytes.splice(offset..end, replacement);
    }
    assert_resealed_refused(
        execution,
        &settled,
        &medium,
        original,
        bytes,
        "settlement command partition omits",
    );
}

fn reopen(
    execution: &ExecutionRequest<'_, '_>,
    settled: &Settled,
    medium: &std::sync::Arc<TestDurableMedium>,
) -> (
    RelationalRuntime,
    RelationalInstalledApplicationPublicationAuthority,
    RecoveryCoverage,
) {
    let mut reopened = RelationalRuntimeApi::builder()
        .schema_registry(settled.world.registry.clone().unwrap())
        .build_durable(medium.attachment())
        .unwrap();
    let receipt = reopened
        .prepare_initial_schema_installation()
        .unwrap()
        .install(worth_relational::facade::schema::RelationalSchemaRegistry::new())
        .unwrap();
    let plan = reopened
        .durability()
        .recovery_plan_from_source(
            execution,
            medium.recovery_source(),
            RecoveryVerificationMode::NormalRecoveryVerification,
        )
        .expect("original settlement evidence readmits");
    let outcome = reopened
        .durability_recovery()
        .recover(execution, plan)
        .expect("recorded settlement evidence accounts for every replay allocation");
    let receipt = reopened
        .readmit_recovered_initial_schema_installation(receipt)
        .unwrap();
    let (_, installed) = receipt.issue_application_publication_owner();
    let installed = installed.with_source_scope_owned_producers([(OWNED.into(), KindId(1))]);
    (reopened, installed, outcome.coverage)
}

fn assert_current(
    execution: &ExecutionRequest<'_, '_>,
    settled: &Settled,
    reopened: &RelationalRuntime,
    installed: &RelationalInstalledApplicationPublicationAuthority,
    commit: worth_relational::facade::history::CommitId,
) {
    let basis = reopened
        .observe_branch(&reopened.main_branch_identity())
        .unwrap()
        .1;
    assert_eq!(basis.observation().commit_id(), Some(commit));
    let current = |source| {
        reopened
            .readmit_current_owned_output_successor(
                execution,
                installed,
                &basis,
                OWNED,
                &settled.meaning(source),
            )
            .unwrap()
            .expect("a current output")
            .authority()
            .publication_coordinate()
    };
    let mut slots = settled
        .sources()
        .into_iter()
        .map(|source| {
            let (anchor, slot) = current(source);
            assert_eq!(anchor, commit.0);
            slot
        })
        .collect::<Vec<_>>();
    slots.sort_unstable();
    slots.dedup();
    assert_eq!(slots.len(), 3);
    assert_eq!(
        current(settled.world.carrier),
        settled.unrelated.authority().publication_coordinate(),
    );
}

fn assert_corrupt_publication_refused(
    execution: &ExecutionRequest<'_, '_>,
    medium: &TestDurableMedium,
    commit: worth_relational::facade::history::CommitId,
) {
    use worth_relational::facade::durability::{
        RelationalCanonicalCommitArtifact as Artifact,
        RelationalCanonicalCommitArtifactFrameRefusal as Frame,
        RelationalCanonicalCommitArtifactRefusal as Refusal,
    };
    let original = medium
        .committed_artifacts()
        .unwrap()
        .into_iter()
        .find(|artifact| artifact.commit_id() == commit)
        .expect("the settlement has a WAL artifact");
    Artifact::readmit(original.as_bytes(), execution).expect("original evidence readmits");
    let mut damaged = original.as_bytes().to_vec();
    let publication = b"coupled_authored_publication";
    let offset = damaged
        .windows(publication.len())
        .position(|bytes| bytes == publication)
        .expect("the WAL contains the coupled publication evidence");
    damaged[offset] ^= 1;
    let refusal = Artifact::readmit(&damaged, execution)
        .expect_err("altered settlement evidence must refuse");
    assert!(
        matches!(
            refusal,
            Refusal::Frame(Frame::DigestMismatch { .. } | Frame::SealMismatch)
        ),
        "{refusal:?}",
    );
}

fn assert_resealed_untouched_source_refused(
    execution: &ExecutionRequest<'_, '_>,
    settled: &Settled,
    medium: &std::sync::Arc<TestDurableMedium>,
    commit: worth_relational::facade::history::CommitId,
) {
    use crate::messagepack_value_spans::field;
    let original = medium
        .committed_artifacts()
        .unwrap()
        .into_iter()
        .find(|artifact| artifact.commit_id() == commit)
        .unwrap();
    let mut bytes = crate::canonical_commit_frame::logical_frame(original.as_bytes());
    let wire = &bytes[66..];
    let event = field(field(wire, "canonical"), "coupled_authored_publication");
    let roster = field(field(field(event, "sources"), "Settlement"), "sources");
    let mut sources: Vec<worth_relational::facade::identity::EntityId> =
        rmp_serde::from_slice(roster).unwrap();
    let untouched = settled.world.carrier;
    let index = sources
        .binary_search(&untouched)
        .expect_err("carrier is untouched");
    sources.insert(index, untouched);
    let start = roster.as_ptr() as usize - bytes.as_ptr() as usize;
    let end = start + roster.len();
    bytes.splice(start..end, rmp_serde::to_vec_named(&sources).unwrap());
    assert_resealed_refused(
        execution,
        settled,
        medium,
        original,
        bytes,
        "settlement source roster differs",
    );
}

fn assert_resealed_refused(
    execution: &ExecutionRequest<'_, '_>,
    settled: &Settled,
    medium: &std::sync::Arc<TestDurableMedium>,
    original: worth_relational::facade::durability::RelationalCanonicalCommitArtifact,
    mut bytes: Vec<u8>,
    expected: &str,
) {
    use worth_relational::facade::durability::RelationalCanonicalCommitArtifact as Artifact;
    crate::canonical_commit_frame::reseal(&mut bytes);
    Artifact::readmit(&bytes, execution).expect("the changed header is structurally valid");
    medium.replace_artifact(Artifact::from_untrusted_bytes(bytes).unwrap());

    let mut target = RelationalRuntimeApi::builder()
        .schema_registry(settled.world.registry.clone().unwrap())
        .build_durable(medium.attachment())
        .unwrap();
    target
        .prepare_initial_schema_installation()
        .unwrap()
        .install(worth_relational::facade::schema::RelationalSchemaRegistry::new())
        .unwrap();
    let plan = target
        .durability()
        .recovery_plan_from_source(
            execution,
            medium.recovery_source(),
            RecoveryVerificationMode::NormalRecoveryVerification,
        )
        .expect("the sealed WAL is readable");
    let refusal = target
        .durability_recovery()
        .recover(execution, plan)
        .unwrap_err();
    assert!(format!("{refusal:?}").contains(expected), "{refusal:?}");
    medium.replace_artifact(original);
}
