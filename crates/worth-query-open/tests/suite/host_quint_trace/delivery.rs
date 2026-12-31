//! The second interest on a shared watch, projected independently of the
//! opener. Each observation records real callback entries, the authority
//! fence and (on drain) the rank reconstructed from delivered frames.
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use super::super::fixture::{grant, Held, Seen, SCOPE, VIEWER};
use super::super::live_footprints::{configured, insert, set, Account, OpenByCode, World};
use super::{flag, op, same_as_committed, Trace};
use worth_query_host::{GrantTarget, Pace};

const DELIVERY: &str = include_str!("../../../../../proofs/quint/host/delivery.itf.json");

#[test]
fn overflow_rearms_and_revocation_during_delivery_owes_one_more_pass() {
    let World {
        home,
        editor,
        viewer,
        ..
    } = configured(|config| {
        config.delivery(worth_query_open::DeliveryPolicy {
            live_capacity: NonZeroUsize::MIN,
            ..Default::default()
        })
    });
    let row = insert(&editor, "bolt", 1);
    // Governance commits on MAIN. A data callback retains the writer's
    // branch lane, so use a separate branch to exercise a real overlap.
    let branch = editor.branches().create("live").unwrap();
    editor.branches().switch(branch).unwrap();
    viewer.branches().switch(branch).unwrap();
    let streams = viewer.live_streams().unwrap();
    let open = || {
        streams
            .live(OpenByCode { code: 1 }, Pace::immediate())
            .unwrap()
    };
    let mut fast = Held::new(open());
    let mut page = Held::new(open());
    let fence = page.delivery().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let current = Arc::new(AtomicUsize::new(0));
    let (entered, started) = mpsc::sync_channel(1);
    let (resume, wait) = mpsc::sync_channel(1);
    let wait = Mutex::new(wait);
    let count = calls.clone();
    let depth = current.clone();
    page.on_dirty(move || {
        depth.fetch_add(1, SeqCst);
        if count.fetch_add(1, SeqCst) == 1 {
            entered.send(()).unwrap();
            wait.lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
        }
        depth.fetch_sub(1, SeqCst);
    })
    .unwrap();
    let mut trace = Trace::new();
    let mut record = |name, rank| {
        trace.push(
            op(name, 0, (0, 0, rank)),
            (
                "ok",
                i64::try_from(calls.load(SeqCst)).unwrap(),
                flag(fence.posture().unwrap().is_some()),
            ),
        );
    };
    record("open", 0);
    for rank in [2, 3] {
        set(&editor, row, Account::RANK, rank);
        record("publish", 0);
        assert_eq!(fast.poll(), Seen::Rows(1));
    }
    drop(fast);
    assert_eq!(page.poll(), Seen::Rows(1));
    record(
        "drain",
        page.rows()[0]
            .value(Account::RANK)
            .unwrap()
            .present()
            .unwrap(),
    );
    let target = GrantTarget::Scope(SCOPE);
    std::thread::scope(|scope| {
        scope.spawn(|| set(&editor, row, Account::RANK, 4));
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        record("begin", 0);
        home.govern(|tx| tx.revoke(target, worth_query_host::grant_named(b"viewer")))
            .unwrap();
        record("revoke", 0);
        let during = (current.load(SeqCst), calls.load(SeqCst));
        resume.send(()).unwrap();
        assert_eq!(during, (1, 2));
    });
    record("return", 0);
    assert_eq!(calls.load(SeqCst), 3);
    assert_eq!(page.poll(), Seen::Rows(0));
    record("drain", 0);
    grant(&home, ("viewer", viewer.principal()), VIEWER, target);
    record("grant", 0);
    assert_eq!(page.poll(), Seen::Rows(1));
    record(
        "drain",
        page.rows()[0]
            .value(Account::RANK)
            .unwrap()
            .present()
            .unwrap(),
    );
    drop(page);
    record("close", 0);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .census()
            .unwrap()
            .live_subscriptions,
        0
    );
    same_as_committed("delivery.itf.json", DELIVERY, &trace.render());
}
