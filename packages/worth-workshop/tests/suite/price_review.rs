//! A supplier's price change beyond tolerance waits on an intake, never on
//! `MAIN`. It lands only when the buyer has stood behind the new price
//! with a fresh WebAuthn step-up, the buyer approved the merge and the
//! lead, someone else, landed it; the intake goes with it. A concurrent
//! revision on `MAIN` surfaces as a conflict in the review. Nothing sets a
//! price on `MAIN` around the step-up: not a bare revision, and not the
//! sync plugin, which writes no line at all.
use worth_jobs::{InboxStatus, PluginHost};
use worth_query_decl::BoundedString;
use worth_query_host::{
    Acted, BranchId, FreshAuthProof, RefusalKind, ReviewedHead, Run, RunKey, Session,
};
use worth_query_ops::HomeWorker;
use worth_workshop::{
    line_key, line_ref, line_scope, order_ref, order_scope, AcceptPrice, DraftOrder, Error, PoLine,
    PriceEvent, RevisePrice, SupplierPrice, Workshop,
};

use super::desk_world::{Test, World, BOLTS, BOLT_PRICE, ORDER};

const QUOTED: i64 = 140;
/// A price within 5% of the bolt's.
const ABSORBED: i64 = 130;

/// The buyer's order 1 drafted, the supplier's new bolt price quarantined.
fn quarantined(w: &World) -> Test<(HomeWorker<'static, Workshop>, BranchId)> {
    w.draft(ORDER)?;
    let absorbed = PriceEvent {
        number: ORDER,
        line: BOLTS.1,
        seq: 1,
        unit_price_cents: ABSORBED,
    };
    let relayed = w.price_change("price-0", &absorbed)?;
    assert!(relayed.is_none(), "the supplier absorbs a move within 5%");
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
    gated_for(refusal, "unapproved_price")
}

/// Whether `refusal` is `MAIN`'s price gate, refusing for `reason`.
fn gated_for(refusal: &worth_query_host::Error, reason: &str) -> bool {
    refusal.kind() == RefusalKind::Gate && refusal.spec().gate_reason == Some(reason)
}

fn accept_bolts(
    buyer: &Session<Workshop>,
    reviewed: &ReviewedHead,
    key: RunKey,
    price: i64,
    proof: Option<&FreshAuthProof>,
) -> Result<Acted<()>, worth_query_host::Error> {
    let line = line_ref(BOLTS.0, BOLTS.1);
    let acceptance = AcceptPrice { price };
    let run = Run::reviewed(
        reviewed,
        key.with_request(acceptance.request()),
        line.id(),
        acceptance,
    );
    let run = match proof {
        Some(proof) => run.with_proof(proof),
        None => run,
    };
    buyer.act(run, |d, input| {
        d.set(line, PoLine::APPROVED_UNIT_PRICE_CENTS, input.price)
    })
}

/// Whether `refusal` is `MAIN`'s gate refusing a line outside the lines'
/// scope.
fn out_of_scope(refusal: &worth_jobs::Error) -> bool {
    matches!(refusal, worth_jobs::Error::Home(e) if gated_for(e, "wrong_scope"))
}

/// Whether `refusal` is a write to rows its writer's grants do not open,
/// refused before any gate: an insert as out of reach, a change to a row
/// as though the row were not there.
fn unwritable(refusal: &worth_jobs::Error) -> bool {
    let kinds = [RefusalKind::Authz, RefusalKind::NotFound];
    matches!(refusal, worth_jobs::Error::Home(e) if kinds.contains(&e.kind()))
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
    assert!(review.conflicts().is_empty());
    // No quorum: the lead alone lands nothing.
    assert!(w
        .desk
        .land(&lead, w.desk.review(&lead, intake)?, None)
        .is_err());
    // The buyer approves the merge but never stood behind the price: the
    // gate on MAIN refuses it.
    let approval = w.desk.approve(&buyer, &review)?;
    let refused = w
        .desk
        .land(&lead, w.desk.review(&lead, intake)?, Some(&approval));
    assert!(refused_by_gate(refused), "the unapproved price is gated");
    assert!(
        w.desk
            .land(&buyer, w.desk.review(&buyer, intake)?, Some(&approval))
            .is_err(),
        "nor lands its own"
    );
    use worth_query_ops::OpsSessionExt;
    // Standing behind it takes a step-up, which is spent once.
    let shown = buyer.durable_shown()?;
    let saved = shown.review_token()?;
    let key = RunKey::unbounded([18; 32]);
    let unproven = accept_bolts(&buyer, shown.head(), key, QUOTED, None);
    assert!(matches!(
        &unproven,
        Err(e) if e.step_up_subject().is_some()
    ));
    let proof = w.step_up(BOLTS)?;
    let (_, committed) =
        accept_bolts(&buyer, shown.head(), key, QUOTED, Some(&proof))?.executed()?;
    drop(shown);
    let reviewed = buyer.decode_reviewed_head(&saved)?;
    // Current step-up authorization precedes receipt lookup.
    let fresh = w.step_up(BOLTS)?;
    let retry = |price| accept_bolts(&buyer, &reviewed, key, price, Some(&fresh));
    assert!(matches!(retry(QUOTED)?, Acted::Replayed { stamp, .. } if stamp == committed.stamp()));
    assert!(matches!(retry(QUOTED + 1)?, Acted::Conflict));
    // A fresh request still needs an unspent step-up.
    let next = buyer.durable_shown()?;
    assert!(accept_bolts(
        &buyer,
        next.head(),
        RunKey::unbounded([19; 32]),
        QUOTED,
        Some(&proof)
    )
    .is_err());
    assert_eq!(bolt(&w)?, (BOLT_PRICE, QUOTED));
    // MAIN moved, so the buyer reviews and approves again.
    let review = w.desk.review(&buyer, intake)?;
    let approval = w.desk.approve(&buyer, &review)?;
    w.desk
        .land(&lead, w.desk.review(&lead, intake)?, Some(&approval))?;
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
    let mut w = World::open()?;
    let (_worker, intake) = quarantined(&w)?;
    let buyer = w.buyer_session()?;
    use worth_query_ops::OpsSessionExt;
    let stale = buyer.durable_shown()?;
    w.draft(ORDER + 1)?;
    let proof = w.step_up(BOLTS)?;
    let key = RunKey::unbounded([21; 32]);
    let moved = accept_bolts(&buyer, stale.head(), key, 130, Some(&proof));
    assert!(matches!(
        moved,
        Err(ref e) if e.is_lost_race()
    ));
    accept_bolts(
        &buyer,
        buyer.durable_shown()?.head(),
        key,
        130,
        Some(&proof),
    )?
    .executed()?;
    w.desk.revise_price(&buyer, BOLTS, 130)?;
    let review = w.desk.review(&buyer, intake)?;
    let conflicts = review.conflicts().len();
    assert!(conflicts > 0, "the review names the conflict");
    w.desk.reject(&w.session(w.lead)?, intake)?;
    assert!(w.desk.price_intakes()?.is_empty());
    assert_eq!(bolt(&w)?, (130, 130));
    Ok(())
}

#[test]
fn a_price_written_straight_onto_main_lands_only_once_stepped_up_to() -> Test {
    let mut w = World::open()?;
    w.draft(ORDER)?;
    let buyer = w.buyer_session()?;
    let line = line_ref(BOLTS.0, BOLTS.1);
    use worth_query_ops::OpsSessionExt;
    let direct = buyer.act(
        Run::reviewed(
            buyer.durable_shown()?.head(),
            worth_query_host::RunKey::unbounded([37; 32]).with_request([1; 32]),
            line.id(),
            SupplierPrice {},
        ),
        |d, _| d.set(line, PoLine::UNIT_PRICE_CENTS, QUOTED),
    );
    assert!(
        matches!(&direct, Err(e) if gated(e)),
        "{:?}",
        direct.map(drop)
    );
    // Nor does the buyer's own revision before it stood behind the price.
    let revised = w.desk.revise_price(&buyer, BOLTS, QUOTED);
    assert!(refused_by_gate(revised), "a revision is gated too");
    assert_eq!(bolt(&w)?, (BOLT_PRICE, BOLT_PRICE));
    // Once the buyer steps up to approve it, the revision lands.
    let proof = w.step_up(BOLTS)?;
    accept_bolts(
        &buyer,
        buyer.durable_shown()?.head(),
        RunKey::unbounded([21; 32]),
        QUOTED,
        Some(&proof),
    )?
    .executed()?;
    w.desk.revise_price(&buyer, BOLTS, QUOTED)?;
    assert_eq!(bolt(&w)?, (QUOTED, QUOTED));
    Ok(())
}

#[test]
fn the_sync_plugins_own_session_writes_no_line_on_main() -> Test {
    let w = World::open()?;
    w.draft(ORDER)?;
    let sync = PluginHost::open_session(w.desk.home(), w.sync.installed.plugin_id())?;
    let line = line_ref(BOLTS.0, BOLTS.1);
    let revised = sync.act(Run::fresh(sync.principal(), RevisePrice {}), |d, _| {
        Ok(d.set(line, PoLine::UNIT_PRICE_CENTS, QUOTED)?)
    });
    assert!(
        matches!(&revised, Err(e) if unwritable(e)),
        "{:?}",
        revised.map(drop)
    );
    let total = w.order(ORDER)?.total_cents;
    let sku = BoundedString::new("ROGUE")?;
    let rogue = || PoLine {
        po: order_ref(ORDER),
        number: ORDER,
        line: 3,
        sku: sku.clone(),
        quantity: 1,
        unit_price_cents: 1,
        approved_unit_price_cents: 1,
        line_total_cents: 0,
    };
    let drafted = sync.act(Run::fresh(sync.principal(), DraftOrder {}), |d, _| {
        Ok(d.in_scope(line_scope())
            .insert_keyed(&line_key(ORDER, 3), rogue())?)
    });
    assert!(
        matches!(&drafted, Err(e) if unwritable(e)),
        "{:?}",
        drafted.map(drop)
    );
    // The orders' scope, which it writes, holds no line MAIN lands: keyed
    // or not, the gate refuses it.
    let keyed = sync.act(Run::fresh(sync.principal(), DraftOrder {}), |d, _| {
        let line = d
            .in_scope(order_scope())
            .insert_keyed(&line_key(ORDER, 3), rogue())?;
        Ok(line)
    });
    assert!(
        matches!(&keyed, Err(e) if out_of_scope(e)),
        "{:?}",
        keyed.map(drop)
    );
    let unkeyed = sync.act(Run::fresh(sync.principal(), DraftOrder {}), |d, _| {
        let line = d.in_scope(order_scope()).insert(rogue())?;
        Ok(line)
    });
    assert!(
        matches!(&unkeyed, Err(e) if out_of_scope(e)),
        "{:?}",
        unkeyed.map(drop)
    );
    assert_eq!(bolt(&w)?, (BOLT_PRICE, BOLT_PRICE));
    let order = w.order(ORDER)?;
    assert_eq!(order.lines.len(), 2, "no line was added");
    assert_eq!(order.total_cents, total);
    Ok(())
}
