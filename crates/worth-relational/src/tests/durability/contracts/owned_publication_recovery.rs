//! Exact replay evidence for source-owned output publications.
use super::record_allocation_recovery::replay_owned_output;
use crate::durability::data::RecoveryFailureClass;
use crate::tests::support::{
    expect_durability_failure, replay_resealed_owned_output_birth,
    replay_resealed_owned_output_retirement,
};
use std::sync::Arc;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeBodyFieldsPort as _;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeBodyOwnerPort as _;

#[test]
fn tail_replay_derives_owned_publication_allocations_from_the_recorded_publication() {
    for retire in [false, true] {
        replay_owned_output(retire, |_| {}).expect("recorded publication accounts for allocations");
    }
}

#[test]
fn tail_replay_refuses_retirement_when_its_cascade_evidence_is_removed() {
    let stop = replay_owned_output(true, |body| {
        assert!(body
            .owner_authored_cascade_retirement_mut()
            .take()
            .is_some());
    })
    .expect_err("replay must have the recorded retirement to discharge ownership");
    assert!(stop.contains("OwnedPublicationRequiresCascade"), "{stop}");
}

#[test]
fn wal_replay_authenticates_a_later_authored_co_anchor() {
    let (outcome, recovered_commits) =
        replay_resealed_owned_output_retirement(|_, _| {}, |_, _, _| {});
    outcome.expect("replay authenticates the distinct authored births");
    assert!(recovered_commits > 0);
}

#[test]
fn wal_replay_refuses_resealed_retirement_with_a_wrong_anchor_birth() {
    for tamper_co_anchor in [false, true] {
        let (outcome, recovered_commits) = replay_resealed_owned_output_retirement(
            |fixture, body| {
                let wrong_birth = fixture.born.commit.commit_id;
                let record = Arc::get_mut(
                    body.owner_authored_cascade_retirement_mut()
                        .as_mut()
                        .unwrap(),
                )
                .expect("the rewrite owns the decoded retirement");
                assert_eq!(record.anchor, fixture.source);
                let birth = if tamper_co_anchor {
                    &mut record.co_anchors[0].1
                } else {
                    &mut record.birth
                };
                assert_ne!(*birth, wrong_birth);
                *birth = wrong_birth;
            },
            |fixture, retirement, readmitted| {
                let wrong_birth = fixture.born.commit.commit_id;
                assert_eq!(readmitted.commit_id(), retirement.commit.commit_id);
                let record = readmitted.envelope().authored_source_retirement().unwrap();
                let birth = if tamper_co_anchor {
                    record.co_anchors[0].1
                } else {
                    record.birth
                };
                assert_eq!(birth, wrong_birth);
            },
        );
        let refusal = expect_durability_failure(
            outcome.expect_err("the recovered predecessor must authenticate each recorded birth"),
        );
        assert_eq!(refusal.class, RecoveryFailureClass::ReplayFailure);
        assert!(
            refusal
                .detail
                .contains("authored retirement birth mismatch"),
            "{refusal:?}"
        );
        assert_eq!(recovered_commits, 0);
    }
}

#[test]
fn tail_replay_refuses_ownership_evidence_its_recorded_publication_does_not_derive() {
    use crate::history::data::CanonicalRecordAllocation as Allocation;
    use crate::{identity::data::RelationId, transactions::data::RecordRef};
    type Body = crate::history::data::CanonicalCommitEnvelopeBody;
    let without_publication: fn(&mut Body) = |body| *body.owner_required_output_origin_mut() = None;
    let recorded_unowned: fn(&mut Body) = |body| {
        let origin = body.owner_required_output_origin().as_deref().unwrap();
        let mut origin: crate::history::data::CanonicalRequiredOutputOrigin =
            rmp_serde::from_slice(&rmp_serde::to_vec(origin).unwrap()).unwrap();
        origin.source_scope_owned = false;
        *body.owner_required_output_origin_mut() = Some(std::sync::Arc::new(origin));
    };
    let extra_allocation: fn(&mut Body) = |body| {
        let mut allocations = body.record_allocations().to_vec();
        let last = allocations.last().unwrap().clone();
        let RecordRef::Relation(id) = *last.record() else {
            panic!("ownership completion allocates relations last")
        };
        let slot = id.local_slot_value() + 1;
        let next = RecordRef::Relation(RelationId::new(
            id.partition_id,
            slot,
            id.generation_value(),
        ));
        allocations.push(Allocation::with_origin(
            last.ordinal() + 1,
            next,
            last.origin(),
        ));
        body.install_record_allocations(allocations);
    };
    let tampers = [(7, without_publication), (7, recorded_unowned)];
    for (remaining, tamper) in tampers.into_iter().chain([(1, extra_allocation)]) {
        let refusal = replay_owned_output(false, tamper).expect_err("unaccounted evidence refuses");
        let expected = format!("ReplayEvidenceRemaining {{ remaining: {remaining} }}");
        assert!(refusal.contains(&expected), "{refusal}");
    }
}

#[test]
fn replay_rejects_a_birth_with_a_different_predecessor_digest() {
    use worth_dst::{DstRunner, Seed, Spec};

    for seed in 0..256 {
        DstRunner::run(&Spec::new(Seed::new(seed), 1_700_000_000, 1), |_, run| {
            let locus = run.rng().pick(&[0, 7, 15, 23, 31]);
            let refusal = replay_resealed_owned_output_birth(|body| {
                use worth_relational_branch::internal_port::branch::{
                    basis_descriptor::{
                        RelationalBranchBasisDescriptor, RelationalLiveBranchBasisDescriptorAxes,
                    },
                    basis_descriptor_owner::RelationalBranchBasisDescriptorOwnerPort as _,
                };
                let origin =
                    Arc::get_mut(body.owner_required_output_origin_mut().as_mut().unwrap())
                        .expect("the decoded birth has one owner");
                let basis = &origin.basis;
                let mut digest = basis.schema_commitment();
                digest[locus] ^= 1;
                origin.basis = RelationalBranchBasisDescriptor::with_recorded_posture(
                    RelationalLiveBranchBasisDescriptorAxes {
                        runtime_instance_id: basis.runtime_instance_id(),
                        branch_id: basis.shared_branch_id().clone(),
                        reference: basis.reference().clone(),
                        truth_version: basis.truth_version(),
                        root_identity: basis.root_identity(),
                        schema_commitment: digest,
                        visibility_commitment: basis.visibility_commitment(),
                    },
                    basis.posture(),
                );
            });
            let refusal = expect_durability_failure(refusal);
            assert_eq!(refusal.class, RecoveryFailureClass::ReplayFailure);
            assert!(
                refusal.detail.contains("output publication basis differs"),
                "seed {seed}: {refusal:?}"
            );
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap();
    }
}
