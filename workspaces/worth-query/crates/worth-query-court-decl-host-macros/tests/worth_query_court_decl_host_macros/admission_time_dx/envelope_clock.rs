//! A multi-stage edit envelope shares one admission instant across every
//! stage and the commit, even when the source ticks on each read.
use crate::time::TickingClock;

use worth_query_decl::facade::application_program::ApplicationNoOutputGraph;
use worth_query_host::facade::admission::authenticated_principal::{
    WorthQueryAdmissionClock, WorthQueryCancellationSource, WorthQueryRequestScope,
};
use worth_query_host::facade::application_entry::WorthQueryEditEnvelopeOutcome;

use super::program::{open_with, owner};
use super::schema::StampLot;
use super::{at, date, lot_n};

#[test]
fn every_stage_of_one_envelope_and_its_commit_observe_one_ticking_reading() {
    let funding = worth_query_host::facade::historical_cursor::SerialRequest::from_memory(
        worth_query_host::facade::historical_cursor::SerialMemoryBudget::new(Some(
            256 * 1024 * 1024,
        )),
        worth_query_host::facade::historical_cursor::CancellationSource::new().token(),
        None,
    );
    let start = at(2026, 11, 27, 1, 30);
    let home = open_with(TickingClock::new(start));
    let session = home.session(owner(&home));
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        WorthQueryAdmissionClock::system(),
    );
    let request = session.request(&scope);
    let stamp = |lot| StampLot {
        lot,
        effective_on: date(2026, 11, 26),
        expires_on: date(2026, 12, 31),
    };
    let mut envelope = request
        .edit_envelope()
        .ordered()
        .idempotency(11_u64)
        .runtime_stages(home.runtime());
    envelope.push_stage::<ApplicationNoOutputGraph, _>(stamp(1));
    envelope.push_stage::<ApplicationNoOutputGraph, _>(stamp(2));
    // Each stage handler reads twice; `TrustedDates` refuses any stamp that
    // differs from the commit's own instant.
    let outcome = envelope
        .execute_performed(
            worth_query_host::facade::historical_cursor::ExecutionRequest::serial(&funding),
        )
        .expect("the envelope executes");
    assert!(
        matches!(outcome, WorthQueryEditEnvelopeOutcome::Committed(_)),
        "{outcome:?}"
    );
    let (first, second) = (lot_n(&home, 1).stamped_at, lot_n(&home, 2).stamped_at);
    assert_eq!(first, second, "both stages observe one instant");
    assert!(first.micros_since_unix_epoch >= start.micros_since_unix_epoch);
}

#[test]
fn a_later_stage_precondition_refusal_leaves_the_envelope_unpublished() {
    let funding = worth_query_host::facade::historical_cursor::SerialRequest::from_memory(
        worth_query_host::facade::historical_cursor::SerialMemoryBudget::new(Some(
            256 * 1024 * 1024,
        )),
        worth_query_host::facade::historical_cursor::CancellationSource::new().token(),
        None,
    );
    use super::schema::LotFacts;
    use std::error::Error;
    use worth_query_decl::facade::application_schema::{
        ApplicationEncodedScalarValue, TypedMutationPreconditions,
    };
    use worth_query_host::facade::application_entry::{
        WorthQueryApplicationRequestMutationDenial, WorthQueryEditEnvelopeSubject,
        WorthQueryEditStageControls,
    };

    let home = open_with(TickingClock::new(at(2026, 11, 27, 1, 30)));
    let before = home.committed_basis_version();
    let session = home.session(owner(&home));
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        WorthQueryAdmissionClock::system(),
    );
    let request = session.request(&scope);
    let stamp = |lot| StampLot {
        lot,
        effective_on: date(2026, 11, 26),
        expires_on: date(2026, 12, 31),
    };
    let mut envelope = request
        .edit_envelope()
        .ordered()
        .idempotency(61_u64)
        .runtime_stages(home.runtime());
    envelope.push_stage::<ApplicationNoOutputGraph, _>(stamp(1));
    let impossible = TypedMutationPreconditions::new()
        .expect_fact(
            super::schema::LotRow::COL.expires_on,
            ApplicationEncodedScalarValue::try_new(date(2036, 1, 1)).unwrap(),
        )
        .unwrap();
    envelope.push_stage_with_controls::<ApplicationNoOutputGraph, _, _>(
        stamp(2),
        (),
        WorthQueryEditStageControls::default().preconditions(impossible),
    );
    let failure = envelope
        .execute_performed(
            worth_query_host::facade::historical_cursor::ExecutionRequest::serial(&funding),
        )
        .expect_err("the second lot does not satisfy the stage precondition");
    assert!(matches!(
        failure.subject(),
        WorthQueryEditEnvelopeSubject::Stage { ordinal: 1, .. }
    ));
    let request_denial = std::iter::successors(failure.source(), |&source| source.source())
        .find_map(|source| source.downcast_ref::<WorthQueryApplicationRequestMutationDenial>());
    assert!(matches!(
        request_denial,
        Some(WorthQueryApplicationRequestMutationDenial::Authorization(_))
    ));
    assert!(!home.committed_basis_version().changed_since(before));
}

#[test]
fn the_envelope_preserves_the_invariant_refusal_and_its_abort() {
    use super::invariant::{backdated_message, BACKDATED};
    use super::{assert_refusal, lot};
    use worth_query_host::facade::primary_graph::{
        WorthQueryApplicationCommitDenialKind, WorthQueryApplicationUncommitted,
    };

    let funding = worth_query_host::facade::historical_cursor::SerialRequest::from_memory(
        worth_query_host::facade::historical_cursor::SerialMemoryBudget::new(Some(
            256 * 1024 * 1024,
        )),
        worth_query_host::facade::historical_cursor::CancellationSource::new().token(),
        None,
    );
    let home = open_with(TickingClock::new(at(2026, 11, 27, 1, 30)));
    let before = home.committed_basis_version();
    let original = lot(&home);
    let session = home.session(owner(&home));
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        WorthQueryAdmissionClock::system(),
    );
    let outcome = session
        .request(&scope)
        .edit_envelope()
        .ordered()
        .stage::<ApplicationNoOutputGraph, _>(StampLot {
            lot: 1,
            effective_on: date(2020, 1, 1),
            expires_on: date(2027, 1, 1),
        })
        .idempotency(72_u64)
        .execute_performed(
            home.runtime(),
            worth_query_host::facade::historical_cursor::ExecutionRequest::serial(&funding),
        )
        .expect("the authored stage reaches commit");
    let WorthQueryEditEnvelopeOutcome::Uncommitted(WorthQueryApplicationUncommitted::Denied(
        denial,
    )) = outcome
    else {
        panic!("the invariant refuses the envelope: {outcome:?}");
    };
    assert_eq!(
        denial.kind(),
        WorthQueryApplicationCommitDenialKind::CustomInvariantDenied
    );
    assert_refusal(denial.domain_refusal(), BACKDATED, &backdated_message(1));
    assert!(!home.committed_basis_version().changed_since(before));
    assert_eq!(lot(&home), original);
}
