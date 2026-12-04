//! Cold pairing rejects membership changes even when the roster reseals its catalog.
use super::*;
use crate::branch::{
    basis_descriptor::{
        RelationalBranchBasisDescriptor, RelationalBranchBasisPosture,
        RelationalLiveBranchBasisDescriptorAxes,
    },
    reference::observation::relational_branch_observation,
    version::RelationalBranchVersion,
};
use crate::history::data::{
    canonical_commit_envelope::required_output_origin::fixture_birth::describe_birth, BranchId,
    RelationalCommitReceipt,
};
use crate::identity::data::PartitionId;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use worth_foundational::{FoundationalBranchReferenceGeneration, FoundationalBranchTarget};

#[test]
fn changed_membership_with_a_matching_catalog_refuses_at_independent_presence() {
    let reference = relational_branch_observation(
        1,
        "main",
        FoundationalBranchTarget::empty(),
        FoundationalBranchReferenceGeneration::initial(),
    )
    .unwrap();
    let basis = RelationalBranchBasisDescriptor::with_posture(
        RelationalLiveBranchBasisDescriptorAxes {
            runtime_instance_id: 1,
            branch_id: BranchId("main".into()).into(),
            reference,
            truth_version: RelationalBranchVersion::initial(),
            root_identity: 1,
            schema_commitment: [0; 32],
            visibility_commitment: [0; 32],
        },
        RelationalBranchBasisPosture::Live,
    );
    let commit = RelationalCommitReceipt {
        commit_id: CommitId(1),
        version_id: VersionId(1),
        branch_id: BranchId("main".into()),
        parents: None.into(),
    };
    let id = EntityId::new(PartitionId::main(), 12, 1);
    let mut origin = describe_birth(commit, basis, id, Vec::new());
    origin.source_scope_owned = true;
    let mut row = record::Publication {
        origin: Arc::new(origin),
        ordinal: 0,
        custody: CommitId(1),
        membership: Default::default(),
    };
    let digest = seal_membership(&row);
    let presence = RoutePresence::published(&row.origin, row.custody(), digest);
    let mut route = record::Route {
        meaning: row.origin.meaning.clone(),
        publication: CommitId(1),
        digest,
    };
    assert!(validate_pair(id, &row, &digest, &route, &presence).is_ok());

    let origin = Arc::get_mut(&mut row.origin).unwrap();
    let substitute = EntityId::new(PartitionId::main(), 13, 1);
    origin.members[0].id = substitute;
    origin.outputs[0] = substitute;
    let digest = seal_membership(&row);
    route.digest = digest;
    assert!(record::route_matches(&row, &digest, &route));
    assert!(presence.valid_digest());
    let error = validate_pair(id, &row, &digest, &route, &presence).unwrap_err();
    let TransactionCommitError::Publication { error, .. } = error else {
        panic!("expected typed custody corruption, got {error:?}");
    };
    assert!(matches!(
        error.authored_retirement_refusal(),
        Some(
            crate::publication::data::AuthoredRetirementRefusal::CorruptCurrentOwnership {
                publication: CommitId(1)
            }
        )
    ));
    assert_eq!(
        error.context.affected_records.first(),
        Some(&RecordRef::Entity(row.origin.meaning.source_scope))
    );
}

fn seal_membership(row: &record::Publication) -> [u8; 32] {
    use record::origin_commitment::OriginRoots;
    use record::origin_entries::{entries, EntryKey};
    use worth_relational_storage::internal_port::storage::substrate::digest_index::DigestIndex;
    let mut members = DigestIndex::default();
    for entry in entries(&row.origin) {
        let EntryKey::Member(key) = entry.key() else {
            panic!("fixture has only entity members");
        };
        let mut preimage = format!("m{key:032x}").into_bytes();
        serde_json::to_writer(&mut preimage, &entry).unwrap();
        members
            .set(key, Some(Sha256::digest(preimage).into()))
            .unwrap();
    }
    let empty_relations = DigestIndex::default().digest();
    let roots = OriginRoots::new(members.digest(), empty_relations);
    let reference = record::PublicationReference::new(&row.origin, row.ordinal, row.custody, roots);
    Sha256::digest(serde_json::to_vec(&reference).unwrap()).into()
}
