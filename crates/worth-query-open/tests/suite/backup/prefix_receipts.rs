//! A receipt for a held prefix of an offer in parts carries the source's
//! prefix evidence, never its evidence for the point itself: cut down to
//! `token || point`, it confirms nothing, so the source keeps sending the
//! offer and no reader is delegated to a point the follower lacks.
use super::wide_transfers::{config, draw, noise, Sheets, MIB};
use crate::suite::fixture::{entrant, grant, principal, EDITOR, HOME};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use worth_query_open::{RamDisk, RamMedia, ReplicaSite};
use worth_query_ops::OpsSessionExt;

#[test]
fn a_prefix_receipt_cut_to_its_point_confirms_nothing() {
    let (home, _) =
        worth_query_open::HomeBuilder::<Sheets>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap();
    let editor = principal(&home, "editor", EDITOR);
    let peer = entrant(&home, "peer");
    let ability = super::wide_transfers::Operations::Replicate.ability();
    let site = ReplicaSite::new(
        [3; 32],
        [4; 32],
        1,
        ability,
        [5; 32],
        (b"source", b"follower"),
    )
    .unwrap();
    let target = site.target(HOME);
    assert!(matches!(target, worth_query_host::GrantTarget::Scope(key) if key.get() >> 63 == 1));
    grant(&home, ("replicate", peer), &[ability], target);
    let row = draw(&home, editor, 1, &noise(64, 1));
    let source = worth_query_ops::OpsHome::new(&home)
        .replica_source(site.clone())
        .unwrap();
    let r = worth_query_open::HomeBuilder::<Sheets>::new(RamMedia::new(&RamDisk::new()), config())
        .open_replica(site.clone())
        .unwrap();
    let (cut, base) = source.next(peer, &[]).unwrap().unwrap();
    assert_eq!(r.receive(&base).unwrap(), Some(cut));
    r.apply().unwrap();
    let wakes = Arc::new(AtomicUsize::new(0));
    let woken = wakes.clone();
    let route = source
        .connect(peer, [6; 32], move || {
            woken.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    route
        .acknowledge(&source, &r.resume().unwrap(), None)
        .unwrap();
    // A read at the source's head asks the follower only once the route
    // has acknowledged that head.
    let reader = home.session(editor).unwrap();
    let delegated = || {
        let before = wakes.load(Ordering::SeqCst);
        assert_eq!(reader.replicated_row(row).unwrap().number, 1);
        wakes.load(Ordering::SeqCst) > before
    };
    assert!(delegated());

    let _ = draw(&home, editor, 2, &noise(36 * MIB, 2));
    let mut durable = cut;
    let (end, _offer) = loop {
        let (point, bytes) = route.next(&source, &r.resume().unwrap()).unwrap().unwrap();
        let now = r.receive(&bytes).unwrap().unwrap();
        if now == durable {
            break (point, bytes);
        }
        r.apply().unwrap();
        durable = now;
    };
    assert_ne!(end, durable);
    let refused = |held: &[u8]| {
        let cut_down = &held[..76];
        for expected in [None, Some(end)] {
            assert!(matches!(
                route.acknowledge(&source, cut_down, expected),
                Err(ref __e) if __e.code() == "STORE_REPLICA_ROLE"));
        }
        assert!(matches!(
            route.next(&source, cut_down),
            Err(ref __e) if __e.code() == "STORE_REPLICA_ROLE"));
        assert!(route.current().unwrap());
        assert!(!delegated());
    };
    let need_receipt = r.resume().unwrap();
    assert!(need_receipt.len() > 81);
    refused(&need_receipt);
    // Complete the have/need handshake so part 0 of the 3-part stream lands.
    route
        .acknowledge(&source, &need_receipt, Some(end))
        .unwrap();
    assert!(!delegated());
    let (point, first) = route.next(&source, &need_receipt).unwrap().unwrap();
    assert_eq!(point, end);
    assert_eq!(r.receive(&first).unwrap(), Some(durable));
    let held = r.resume().unwrap();
    assert_eq!(held.len(), 81);
    refused(&held);
    // The genuine prefix receipt continues the offer from its next part.
    route.acknowledge(&source, &held, Some(end)).unwrap();
    assert!(!delegated());
    let (point, lost) = route.next(&source, &held).unwrap().unwrap();
    assert_eq!(point, end);
    assert_ne!(lost, first);
    // That part never arrives: the follower still holds one part and the
    // source sends the same part again.
    let (_, again) = route.next(&source, &r.resume().unwrap()).unwrap().unwrap();
    assert_eq!(again, lost);
    assert_eq!(r.receive(&again).unwrap(), Some(durable));
    refused(&r.resume().unwrap());
    let (_, last) = route.next(&source, &r.resume().unwrap()).unwrap().unwrap();
    assert_eq!(r.receive(&last).unwrap(), Some(end));
    r.apply().unwrap();
    let whole = r.resume().unwrap();
    assert_eq!(whole.len(), 76);
    route.acknowledge(&source, &whole, Some(end)).unwrap();
    assert!(delegated());
    assert!(route.next(&source, &whole).unwrap().is_none());
}
