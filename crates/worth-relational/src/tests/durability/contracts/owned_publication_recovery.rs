//! Exact replay evidence for source-owned output publications.
use super::record_allocation_recovery::replay_owned_output;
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
