//! Rewrite an authenticated index binding while retaining original generation bytes.
use super::super::checkpoint_wire_fixture::{array, field, replace_field, rows, CHECKPOINT_MAGIC};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use worth_execution::ExecutionImmutableBytes;
use worth_relational::facade::{
    durability::{RelationalDurableMemberLocator, RelationalNativeCheckpoint},
    history::BranchId,
    indexes::{DerivedIndexGeneration, DerivedIndexGenerationId, DerivedIndexId},
};
use worth_testkit_relational::{
    cold_recovery::members_source,
    durable_medium::immutable_members::ImmutableCheckpointMemberSource,
};

/// Change only the basis binding and its member locator. Generation bytes,
/// including their individual digests, come from the original writer.
pub(super) fn rebind_checkpoint(
    checkpoint: &RelationalNativeCheckpoint,
    lawful: &DerivedIndexGeneration,
    foreign: &DerivedIndexGeneration,
) -> (
    RelationalNativeCheckpoint,
    Arc<ImmutableCheckpointMemberSource>,
) {
    let mut source = members_source(checkpoint);
    let members = &mut Arc::get_mut(&mut source).unwrap().members;
    let payload = checkpoint.bytes().strip_prefix(CHECKPOINT_MAGIC).unwrap();
    let manifest = field(payload, "manifest");
    let locator: RelationalDurableMemberLocator =
        rmp_serde::from_slice(field(manifest, "derived_indexes")).unwrap();
    const INDEX_MEMBER_HEADER: &[u8] = b"WORTH-REL-MBR1\n\x00\x01\x02";
    let member = members[&locator].bytes();
    let mut sections = rows(member.strip_prefix(INDEX_MEMBER_HEADER).unwrap());
    let delta = sections[1];
    let generations: Vec<DerivedIndexGenerationId> =
        rmp_serde::from_slice(field(delta, "generation_ids")).unwrap();
    assert!(generations.contains(&foreign.generation_id));

    let mut bases = rows(field(delta, "bases"));
    let basis = bases
        .iter_mut()
        .find(|basis| {
            let branch: BranchId = rmp_serde::from_slice(field(basis, "branch")).unwrap();
            let version: worth_relational::facade::identity::VersionId =
                rmp_serde::from_slice(field(basis, "version")).unwrap();
            branch == lawful.applicability.branch_id && version == lawful.applicability.version_id
        })
        .unwrap();
    let changed = rebind_basis(basis, lawful, foreign.generation_id);
    *basis = &changed;
    let delta = replace_field(delta, "bases", &array(&bases));
    sections[1] = &delta;
    let member = [INDEX_MEMBER_HEADER, &array(&sections)].concat();
    let locator = RelationalDurableMemberLocator {
        sha256: Sha256::digest(&member).into(),
        length: member.len() as u64,
    };
    members.insert(
        locator,
        ExecutionImmutableBytes::from_external_bytes(Arc::new(member.into_boxed_slice())),
    );
    let manifest = replace_field(
        manifest,
        "derived_indexes",
        &rmp_serde::to_vec_named(&locator).unwrap(),
    );
    let payload = replace_field(payload, "manifest", &manifest);
    (
        RelationalNativeCheckpoint::from_untrusted_bytes([CHECKPOINT_MAGIC, &payload].concat()),
        source,
    )
}

fn rebind_basis(
    basis: &[u8],
    lawful: &DerivedIndexGeneration,
    replacement: DerivedIndexGenerationId,
) -> Vec<u8> {
    let mut bindings: Vec<(DerivedIndexId, DerivedIndexGenerationId)> =
        rmp_serde::from_slice(field(basis, "bindings")).unwrap();
    let (_, generation) = bindings
        .iter_mut()
        .find(|(index, _)| *index == lawful.index_id)
        .unwrap();
    assert_eq!(*generation, lawful.generation_id);
    *generation = replacement;
    replace_field(basis, "bindings", &rmp_serde::to_vec(&bindings).unwrap())
}

pub(super) fn omit_retired_fork_edges(
    checkpoint: &RelationalNativeCheckpoint,
) -> RelationalNativeCheckpoint {
    let payload = checkpoint.bytes().strip_prefix(CHECKPOINT_MAGIC).unwrap();
    let manifest = field(payload, "manifest");
    let naming = field(manifest, "naming");
    assert!(!rows(field(naming, "retired_forks")).is_empty());
    let naming = replace_field(naming, "retired_forks", &array(&[]));
    let manifest = replace_field(manifest, "naming", &naming);
    let payload = replace_field(payload, "manifest", &manifest);
    RelationalNativeCheckpoint::from_untrusted_bytes([CHECKPOINT_MAGIC, &payload].concat())
}
