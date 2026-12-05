//! A bounded transaction tap keeps only its newest events, wakes its callback
//! off the committing thread with no Home lock held, and never holds its Home
//! open: the Home retires with the tap still attached. Refused writes reach
//! only a tap that keeps them.
use std::sync::mpsc;
use std::time::Duration;

use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_decl::facade::application_schema::ApplicationInvariantMarkerIdentity;
use worth_query_host::facade::diagnostics::{TransactionKind, TransactionTapConfig};
use worth_query_host::facade::WorthQueryRefusalCategory as Category;
use worth_query_host::facade::DEFAULT_HOST_EXECUTION_POLICY;
use worth_query_host::Home;

use super::handler::LOT_EXPIRED;
use super::invariant::{BinCapacity, BIN_CAPACITY, BIN_CAPACITY_EXCEEDED};
use super::program::{config, local_principal, open_memory, principal, StockProgram};
use super::schema::{ReceiveLot, ShipLot};

#[test]
fn a_full_tap_keeps_its_newest_events_and_its_home_retires_while_it_is_open() {
    let clock = WorthQueryAdmissionClock::system();
    let home = Home::<StockProgram>::open_memory(config(&clock)).expect("the Home opens");
    let session = home
        .local_session(local_principal("owner"), &clock)
        .expect("the owner's session");
    let owned = session.clone().into_owned();
    let (woke, wakes) = mpsc::channel();
    let config = TransactionTapConfig::bounded(4).expect("a capacity in range");
    let tap = home
        .diagnostics()
        .subscribe_transactions(config, move || {
            let _basis = owned.committed_basis_version();
            let _ = woke.send(());
        })
        .expect("the tap opens");

    for quantity in 50..60 {
        session
            .run(ReceiveLot { lot: 1, quantity })
            .expect("each receipt commits");
    }
    wakes
        .recv_timeout(Duration::from_secs(10))
        .expect("the callback reads the Home without deadlock");

    let held = tap.drain_since(0);
    let seqs: Vec<u64> = held.events.iter().map(|event| event.seq).collect();
    assert_eq!(seqs, vec![7, 8, 9, 10], "{held:#?}");
    assert_eq!((held.dropped_total, held.latest_seq), (6, 10));

    drop(session);
    home.retire(DEFAULT_HOST_EXECUTION_POLICY)
        .unwrap_or_else(|refused| panic!("the Home retires with its tap open: {refused:?}"));
    assert!(tap.drain_since(10).events.is_empty(), "nothing after close");
    drop(tap);
}

/// A refusal moves no head, so it is never a transaction event. A tap that
/// keeps refusals reports each refused write beside the commits, with its
/// codes, the invariant that refused, the unchanged head and its work; a
/// plain tap on the same Home keeps none.
#[test]
fn a_refusal_tap_keeps_each_refused_write_beside_the_commits_and_a_plain_tap_keeps_none() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(&clock);
    let owner = home.session(principal(&home, &clock, "owner"));
    let revoked = home.session(principal(&home, &clock, "revoked"));
    let bounded = || TransactionTapConfig::bounded(8).expect("a capacity in range");
    let diagnostics = home.diagnostics();
    let plain = diagnostics.subscribe_transactions(bounded(), || {}).expect("plain tap");
    let tap = diagnostics
        .subscribe_transactions(bounded().with_refusals(), || {})
        .expect("refusal tap");

    let over = ReceiveLot { lot: 1, quantity: BIN_CAPACITY + 50 };
    owner.run(over.clone()).expect_err("the bin overflows");
    owner.run(ShipLot { lot: 2, quantity: 1 }).expect_err("the lot expired");
    revoked.run(ReceiveLot { lot: 1, quantity: 1 }).expect_err("revoked");
    owner.run(ReceiveLot { lot: 1, quantity: BIN_CAPACITY }).expect("a full bin commits");
    owner.run(over).expect_err("the full bin overflows");

    let held = tap.drain_since(0);
    let [committed] = &held.events[..] else { panic!("one head transition: {held:#?}") };
    let [overflow, expired, denied, after] = &held.refusals[..] else {
        panic!("four refused writes: {held:#?}");
    };
    let seqs: Vec<_> = held.refusals.iter().map(|r| (r.seq, r.after_seq)).collect();
    assert_eq!(seqs, vec![(1, 0), (2, 0), (3, 0), (4, committed.seq)]);
    for refused in &held.refusals {
        assert_eq!(refused.kind, TransactionKind::Action);
        assert_eq!(refused.branch_name, committed.branch_name);
        assert!(refused.head_unchanged(), "nothing committed: {refused:#?}");
    }
    assert_eq!(overflow.operation_id, committed.operation_id);
    assert_eq!(overflow.domain_refusal_code.as_deref(), Some(BIN_CAPACITY_EXCEEDED));
    assert_eq!(overflow.rule.as_deref(), Some(BinCapacity::IDENTIFIER));
    assert_eq!(overflow.category, Some(Category::Validation));
    assert!(overflow.work_ledger.invariant_evals_total() > 0, "{overflow:#?}");
    assert_eq!(expired.domain_refusal_code.as_deref(), Some(LOT_EXPIRED));
    assert_eq!((expired.rule.as_ref(), expired.category), (None, Some(Category::Validation)));
    assert_eq!(denied.category, Some(Category::PermissionDenied));
    assert_eq!((&denied.domain_refusal_code, &denied.rule), (&None, &None));
    assert_eq!(after.head_before, committed.resulting_head, "refused at the committed head");

    let plain = plain.drain_since(0);
    assert_eq!((plain.events.len(), plain.refusals.len()), (1, 0), "{plain:#?}");
}
