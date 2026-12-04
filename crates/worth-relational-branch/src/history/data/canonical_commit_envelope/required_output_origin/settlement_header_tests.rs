//! Corrupt one header field at a time, preserving independent command evidence.
use super::*;
use crate::branch::{
    basis_descriptor::{
        RelationalBranchBasisDescriptor, RelationalBranchBasisPosture,
        RelationalLiveBranchBasisDescriptorAxes,
    },
    reference::observation::relational_branch_observation,
    reference_checkpoint_data::RelationalBranchCellCheckpoint,
    version::RelationalBranchVersion,
};
use crate::history::data::canonical_commit_envelope::tests::envelope_with_patch_and_update_for_test;
use crate::identity::data::PartitionId;
use crate::transactions::data::primitives::RecordRef;
use std::sync::Arc;
use worth_execution::ExecutionWorkCeiling;
use worth_foundational::{FoundationalBranchReferenceGeneration, FoundationalBranchTarget};

#[test]
fn settlement_headers_refuse_empty_unordered_and_foreign_sources_and_required_members() {
    use coupled_authored::{CanonicalCoupledParticipant, CanonicalCoupledParticipation};
    let first = EntityId::new(PartitionId::main(), 2, 1);
    let second = EntityId::new(PartitionId::main(), 3, 1);
    let output = EntityId::new(PartitionId::main(), 9, 1);
    let mut envelope = envelope_with_patch_and_update_for_test(RecordRef::Entity(first), first);
    let body = envelope.body_mut_for_test();
    let reference = relational_branch_observation(
        1,
        "main",
        FoundationalBranchTarget::empty(),
        FoundationalBranchReferenceGeneration::initial(),
    )
    .unwrap();
    let branch_id = body.branch_context.clone();
    let truth_version = RelationalBranchVersion::initial();
    body.branch_cell_checkpoint = Some(RelationalBranchCellCheckpoint {
        runtime_instance_id: 1,
        branch_id: branch_id.clone(),
        observation: reference.clone(),
        truth_version,
        fork_provenance: None,
        fork_source_branch_id: None,
    });
    let basis = RelationalBranchBasisDescriptor::with_posture(
        RelationalLiveBranchBasisDescriptorAxes {
            runtime_instance_id: 1,
            branch_id: branch_id.into(),
            reference,
            truth_version,
            root_identity: 1,
            schema_commitment: [0; 32],
            visibility_commitment: [0; 32],
        },
        RelationalBranchBasisPosture::Live,
    );
    let mut origin =
        super::super::fixture_birth::describe_birth(body.commit.clone(), basis, output, Vec::new());
    origin.meaning.source_scope = first;
    let origin = Arc::new(origin);
    let request = worth_harness::facade::execution_fixture::serial_request();
    let validate = |sources, participation| {
        let group = CanonicalCoupledAuthoredPublication {
            sources: CanonicalCoupledAuthoredSources::Settlement {
                dependent_sources: Vec::new(),
                sources,
                body_commands: vec![0],
            },
            participants: vec![CanonicalCoupledParticipant {
                origin: origin.clone(),
                retirement: None,
                participation,
            }],
            _decoded_memory: None,
        };
        ExecutionWorkCeiling::new(None)
            .run_with_checkpoint(None, Some(&request), |context| {
                body.validate_coupled_authored_header(&group, context)
            })
            .unwrap()
            .0
    };
    assert!(validate(vec![first], CanonicalCoupledParticipation::Edit).is_ok());
    for (sources, participation, expected) in [
        (
            vec![],
            CanonicalCoupledParticipation::Edit,
            "strictly ordered",
        ),
        (
            vec![second, first],
            CanonicalCoupledParticipation::Edit,
            "strictly ordered",
        ),
        (
            vec![second],
            CanonicalCoupledParticipation::Edit,
            "dependent sources differ",
        ),
        (
            vec![first],
            CanonicalCoupledParticipation::Required,
            "different source obligation",
        ),
    ] {
        let refusal = validate(sources, participation).unwrap_err();
        assert!(format!("{refusal:?}").contains(expected), "{refusal:?}");
    }
}
