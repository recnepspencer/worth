//! A bounded transaction tap keeps only its newest events, wakes its callback
//! off the committing thread with no Home lock held, and never holds its Home
//! open: the Home retires with the tap still attached.
use std::sync::mpsc;
use std::time::Duration;

use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::diagnostics::TransactionTapConfig;
use worth_query_host::facade::DEFAULT_HOST_EXECUTION_POLICY;
use worth_query_host::Home;

use super::program::{config, local_principal, StockProgram};
use super::schema::ReceiveLot;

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
