//! A supplier's price change beyond tolerance waits on an intake, never on
//! `MAIN`. It lands only when the buyer has stood behind the new price
//! with a fresh WebAuthn step-up, the buyer approved the merge and the
//! lead, someone else, landed it; the intake goes with it. A concurrent
//! revision on `MAIN` surfaces as a conflict in the review.
use worth_jobs::InboxStatus;
use worth_query_host::{BranchId, HomeWorker, RefusalKind, Run};
use worth_workshop::{line_ref, requires_buyer_review, Error, PoLine, SupplierPrice, Workshop};

use super::desk_world::{Test, World, BOLTS, BOLT_PRICE, ORDER};

const QUOTED: i64 = 140;

/// The buyer's order 1 drafted, the supplier's new bolt price quarantined.
fn quarantined(w: &World) -> Test<(HomeWorker<'static, Workshop>, BranchId)> {
    w.draft(ORDER)?;
    assert!(requires_buyer_review(BOLT_PRICE, QUOTED));
    let (mut worker, _) = w.worker()?;
    let key = w.reprice("price-1", BOLTS, 1, QUOTED)?;
    w.pump(&mut worker, || {
        Ok(!matches!(w.prices.status(key)?, InboxStatus::Accepted))
    })?;
    let InboxStatus::Quarantined { branch_id } = w.prices.status(key)? else {
        return Err(format!("{:?}", w.prices.status(key)?).into());
    };
    Ok((worker, branch_id))
}

fn bolt(w: &World) -> Test<(i64, i64)> {
    let order = w.order(ORDER)?;
    let line = order.lines.first().ok_or("a bolt line")?;
    Ok((line.unit_price_cents, line.approved_unit_price_cents))
}

/// Whether `refusal` is `MAIN`'s price gate refusing an unapproved price.
fn gated(refusal: &worth_query_host::Error) -> bool {
    let reason = refusal.spec().gate_reason;
    refusal.kind() == RefusalKind::Gate && reason == Some("unapproved_price")
}

fn refused_by_gate<T>(result: Result<T, Error>) -> bool {
    match result {
        Err(Error::Jobs(e)) => matches!(&*e, worth_jobs::Error::Home(h) if gated(h)),
        Err(Error::Home(e)) => gated(&e),
        _ => false,
    }
}

#[test]
fn a_price_beyond_tolerance_lands_only_after_step_up_and_a_distinct_approval() -> Test {
    let mut w = World::open()?;
    let (_worker, intake) = quarantined(&w)?;
    assert_eq!(w.desk.price_intakes()?, [intake]);
    assert_eq!(bolt(&w)?, (BOLT_PRICE, BOLT_PRICE), "MAIN holds none of it");
    let (buyer, lead) = (w.buyer_session()?, w.session(w.lead)?);
    let review = w.desk.review(&buyer, intake)?;
    assert!(review.conflicts().is_empty() && review.field_conflicts().is_empty());
    // No quorum: the lead alone lands nothing.
    assert!(w.desk.land(&lead, intake, None).is_err());
    // The buyer approves the merge but never stood behind the price: the
    // gate on MAIN refuses it.
    let approval = w.desk.approve(&buyer, intake, &review)?;
    let refused = w.desk.land(&lead, intake, Some(&approval));
    assert!(refused_by_gate(refused), "the unapproved price is gated");
    assert!(
        w.desk.land(&buyer, intake, Some(&approval)).is_err(),
        "nor lands its own"
    );
    // Standing behind it takes a step-up, which is spent once.
    let unproven = w.desk.accept_price(&buyer, BOLTS, QUOTED, None);
    assert!(
        matches!(&unproven, Err(Error::Home(e)) if matches!(**e, worth_query_host::Error::StepUpRequired(_)))
    );
    let proof = w.step_up(BOLTS)?;
    w.desk.accept_price(&buyer, BOLTS, QUOTED, Some(&proof))?;
    assert!(w
        .desk
        .accept_price(&buyer, BOLTS, QUOTED, Some(&proof))
        .is_err());
    assert_eq!(bolt(&w)?, (BOLT_PRICE, QUOTED));
    // MAIN moved, so the buyer reviews and approves again.
    let review = w.desk.review(&buyer, intake)?;
    let approval = w.desk.approve(&buyer, intake, &review)?;
    w.desk.land(&lead, intake, Some(&approval))?;
    assert_eq!(bolt(&w)?, (QUOTED, QUOTED));
    assert_eq!(w.order(ORDER)?.total_cents, 100 * QUOTED + 100 * 40);
    assert!(
        w.desk.price_intakes()?.is_empty(),
        "the intake went with it"
    );
    Ok(())
}

#[test]
fn a_concurrent_revision_on_main_surfaces_a_conflict_in_the_review() -> Test {
    let w = World::open()?;
    let (_worker, intake) = quarantined(&w)?;
    let buyer = w.buyer_session()?;
    w.desk.revise_price(&buyer, BOLTS, 130)?;
    let review = w.desk.review(&buyer, intake)?;
    let conflicts = review.conflicts().len() + review.field_conflicts().len();
    assert!(conflicts > 0, "the review names the conflict");
    w.desk.reject(&w.session(w.lead)?, intake)?;
    assert!(w.desk.price_intakes()?.is_empty());
    assert_eq!(bolt(&w)?, (130, 130));
    Ok(())
}

#[test]
fn a_price_written_straight_onto_main_is_refused_by_its_gate() -> Test {
    let w = World::open()?;
    w.draft(ORDER)?;
    let buyer = w.buyer_session()?;
    let line = line_ref(BOLTS.0, BOLTS.1);
    let direct = buyer.act::<SupplierPrice, _>(Run::Fresh, line.id(), None, |d| {
        d.set(line, PoLine::UNIT_PRICE_CENTS, QUOTED)
    });
    assert!(
        matches!(&direct, Err(e) if gated(e)),
        "{:?}",
        direct.map(drop)
    );
    assert_eq!(bolt(&w)?, (BOLT_PRICE, BOLT_PRICE));
    // A revision that moves the approval with the price lands.
    w.desk.revise_price(&buyer, BOLTS, QUOTED)?;
    assert_eq!(bolt(&w)?, (QUOTED, QUOTED));
    Ok(())
}
