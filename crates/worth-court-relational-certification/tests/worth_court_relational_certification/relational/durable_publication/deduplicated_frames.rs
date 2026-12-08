//! V14 normalizes the authored values repeated within one canonical commit.
use super::branch_history_publications::{
    create_entity_outcome_on_branch, delete_entity, update_entity,
};
use super::checkpoint_schema_versions::transition_main;
use super::*;
use crate::canonical_commit_frame::{
    is_normalized_smaller, logical_frame, logical_payload, reseal,
};
use worth_foundational::facade::{AspectKey, FieldKey};
use worth_relational::facade::{
    history::BranchId,
    identity::EntityId,
    indexes::{DerivedIndexDefinition, DerivedIndexId, DerivedIndexKind},
    runtime::RelationalRuntime,
    transactions::planned_single_field_locator,
};
use worth_testkit_relational::aspect_storage::publications::changed_entities;

mod refusals;

const KIB: usize = 1024;

/// Deterministic incompressible ASCII, so only genuine repeats can shrink.
pub(super) fn authored_text(seed: u64, len: usize) -> String {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            char::from(b'a' + (state % 26) as u8)
        })
        .collect()
}

/// Index the `name` field and create one entity carrying `key` there.
pub(super) fn indexed_entity(
    request: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    key: &str,
) -> EntityId {
    runtime
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: "deduplicated.name".into(),
            kind: DerivedIndexKind::EntityField {
                field_locator: planned_single_field_locator(
                    AspectKey::new("name").unwrap(),
                    FieldKey::new("name").unwrap(),
                ),
            },
            branch_scoped: false,
            unique_entity_kind: None,
        })
        .unwrap();
    let created = create_entity_outcome_on_branch(request, runtime, key, BranchId("main".into()));
    let entity = changed_entities(&created)[0];
    release_test_commit_snapshot(runtime, &created);
    entity
}

pub(super) fn write(
    request: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    entity: EntityId,
    value: &str,
) {
    let committed = update_entity(request, runtime, entity, value);
    release_test_commit_snapshot(runtime, &committed);
}

pub(super) fn exported(
    request: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
) -> Vec<Artifact> {
    runtime
        .durability()
        .canonical_commit_artifacts(request)
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Repeated exports, independent normalized emission and readmission agree.
fn assert_canonical_parity(request: &ExecutionRequest<'_, '_>, runtime: &RelationalRuntime) {
    let first = exported(request, runtime);
    let second = exported(request, runtime);
    assert_eq!(first.len(), second.len());
    for (artifact, again) in first.iter().zip(second) {
        assert_eq!(artifact.as_bytes(), again.as_bytes());
        let original = Artifact::readmit(artifact.as_bytes(), request).unwrap();
        let mut independent = logical_frame(artifact.as_bytes());
        reseal(&mut independent);
        assert_eq!(artifact.as_bytes(), independent);
        let readmitted = Artifact::readmit(&independent, request).unwrap();
        assert_eq!(readmitted.position(), original.position());
        assert_eq!(readmitted.envelope(), original.envelope());
    }
}

#[test]
fn an_indexed_value_write_stores_its_value_once() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let entity = indexed_entity(request, &runtime, "indexed-subject");
    write(request, &runtime, entity, "abcd");
    let small = exported(request, &runtime).pop().unwrap();
    write(request, &runtime, entity, &authored_text(1, 64 * KIB));
    let large = exported(request, &runtime).pop().unwrap();
    let small_logical = logical_payload(small.as_bytes()).len() + 66;
    let large_logical = logical_payload(large.as_bytes()).len() + 66;
    eprintln!(
        "4 B write: logical {small_logical} B, frame {} B; 64 KiB write: logical {large_logical} B, frame {} B",
        small.as_bytes().len(),
        large.as_bytes().len()
    );
    // The logical commit repeats the value across plan, patch and index lanes.
    assert!(large_logical > 3 * 64 * KIB);
    assert!(is_normalized_smaller(large.as_bytes()));
    assert!(large.as_bytes().len() < 64 * KIB + small.as_bytes().len() + 4 * KIB);
    assert!(large.as_bytes().len() < 85_000);
    assert_canonical_parity(request, &runtime);
}

#[test]
fn replacing_a_large_indexed_value_stores_old_and_new_once_each() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let entity = indexed_entity(request, &runtime, "replaced-subject");
    write(request, &runtime, entity, &authored_text(2, KIB * KIB));
    write(request, &runtime, entity, &authored_text(3, KIB * KIB));
    let replaced = exported(request, &runtime).pop().unwrap();
    let logical = logical_payload(replaced.as_bytes()).len() + 66;
    eprintln!(
        "1 MiB replacement: logical {logical} B, frame {} B",
        replaced.as_bytes().len()
    );
    assert!(logical > 3 * KIB * KIB);
    assert!(replaced.as_bytes().len() < 2 * KIB * KIB + 16 * KIB);
    assert_canonical_parity(request, &runtime);
}

#[test]
fn large_creates_deletes_and_schema_transitions_keep_canonical_parity() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let large = indexed_entity(request, &runtime, &authored_text(4, 64 * KIB));
    let deleted = delete_entity(request, &runtime, large);
    release_test_commit_snapshot(&runtime, &deleted);
    transition_main(request, &runtime, 2, &authored_text(5, 64 * KIB));
    let artifacts = exported(request, &runtime);
    assert!(
        artifacts
            .iter()
            .filter(|artifact| is_normalized_smaller(artifact.as_bytes()))
            .count()
            >= 2
    );
    assert_canonical_parity(request, &runtime);
}

#[test]
fn reopened_homes_restore_checkpointed_and_tail_value_table_replacements() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let medium = TestDurableMedium::new();
    let runtime = durable_runtime(&medium);
    let entity = indexed_entity(request, &runtime, "durable-subject");
    write(request, &runtime, entity, &authored_text(6, KIB * KIB));
    write(request, &runtime, entity, &authored_text(7, KIB * KIB));
    medium.file_checkpoint(capture(request, &runtime));
    write(request, &runtime, entity, &authored_text(8, KIB * KIB));
    let published = medium.committed_artifacts().unwrap();
    assert!(
        published
            .iter()
            .filter(|artifact| is_normalized_smaller(artifact.as_bytes()))
            .count()
            >= 3
    );
    let digests = |artifacts: &[Artifact]| {
        artifacts
            .iter()
            .map(Artifact::payload_digest)
            .collect::<Vec<_>>()
    };
    // The reopen restores the checkpoint and replays a normalized tail; the
    // reopened Home keeps replacing the large indexed value.
    let (reopened, _) = recover(request, &medium);
    assert_eq!(digests(&exported(request, &reopened)), digests(&published));
    write(request, &reopened, entity, &authored_text(11, KIB * KIB));
    let continued = medium.committed_artifacts().unwrap().pop().unwrap();
    assert!(is_normalized_smaller(continued.as_bytes()));
    Artifact::readmit(continued.as_bytes(), request).unwrap();
}

#[test]
fn repeated_commits_preserve_the_named_schema_authority_bytes() {
    use crate::messagepack_value_spans::field;
    use worth_relational::facade::runtime::RelationalRuntimeApi;
    use worth_relational::facade::schema::EntityKindRegistration;
    use worth_testkit_relational::aspect_storage::AspectSchemaFixture;

    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let fixture = AspectSchemaFixture::with_default_declared_aspects(
        worth_relational::facade::config::CascadeDeletePolicy::CascadeDeleteRelations,
    );
    let registry = (100..140).fold(fixture.build_registry(), |registry, kind| {
        registry
            .register_entity_kind(EntityKindRegistration {
                kind_id: KindId(kind),
                kind_name: format!("untouched-{kind}"),
                schema_id: fixture.schema_id.clone(),
                schema_version_id: fixture.schema_version_id,
                aspect_contract_declarations: Default::default(),
            })
            .unwrap()
    });
    let expected = rmp_serde::to_vec_named(&registry.authority_snapshot()).unwrap();
    let medium = TestDurableMedium::new();
    let runtime = RelationalRuntimeApi::builder()
        .schema_registry(registry)
        .build_durable(medium.attachment())
        .unwrap();

    let entity = indexed_entity(request, &runtime, "initial");
    write(request, &runtime, entity, "changed");
    let artifacts = medium.committed_artifacts().unwrap();
    assert_eq!(artifacts.len(), 2);
    for artifact in artifacts {
        let payload = logical_payload(artifact.as_bytes());
        let canonical = field(&payload, "canonical");
        assert_eq!(field(canonical, "schema_authority"), expected);
    }
}
