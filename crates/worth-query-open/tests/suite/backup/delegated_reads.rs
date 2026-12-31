//! Requests leave in grant order. Replies can arrive in either order.
use super::wide_transfers::{draw, Operations, Sheet, Sheets};
use crate::suite::fixture::{clock, entrant, grant, principal, EDITOR, HOME};
use std::sync::mpsc;
use std::time::Duration;
use worth_query_host::TickSpan;
use worth_query_open::{
    CursorKey, HomeConfig, RamDisk, RamMedia, ReplicaRoutingPolicy, ReplicaSite,
};
use worth_query_ops::OpsSessionExt;

#[test]
fn correlated_reads_saturate_then_release_and_expire_independently() {
    let time = clock();
    let config = || HomeConfig::new(HOME, time.clone(), CursorKey::new([2; 32]));
    let policy = ReplicaRoutingPolicy {
        capacity: 2.try_into().unwrap(),
        grant: TickSpan::from_millis(10).unwrap(),
        wait: Duration::from_secs(5),
    };
    let (home, _) = worth_query_open::HomeBuilder::<Sheets>::new(
        RamMedia::new(&RamDisk::new()),
        config().replica_routing(policy),
    )
    .open()
    .unwrap();
    let editor = principal(&home, "editor", EDITOR);
    let peer = entrant(&home, "peer");
    let ability = Operations::Replicate.ability();
    let site = ReplicaSite::new(
        [3; 32],
        [4; 32],
        1,
        ability,
        [5; 32],
        (b"source", b"follower"),
    )
    .unwrap();
    grant(&home, ("replicate", peer), &[ability], site.target(HOME));
    let first = draw(&home, editor, 1, b"first");
    let second = draw(&home, editor, 2, b"second");
    let source = worth_query_ops::OpsHome::new(&home)
        .replica_source(site.clone())
        .unwrap();
    let follower =
        worth_query_open::HomeBuilder::<Sheets>::new(RamMedia::new(&RamDisk::new()), config())
            .open_replica(site)
            .unwrap();
    let (_, base) = source.next(peer, &[]).unwrap().unwrap();
    follower.receive(&base).unwrap();
    follower.apply().unwrap();
    let nonce = follower.challenge().unwrap();
    let server = [6; 32];
    follower.connected(nonce, server).unwrap();
    let connection = ReplicaSite::connection(source.channel(), nonce, server);
    let (notify, wakes) = mpsc::channel();
    let route = source
        .connect(peer, connection, move || notify.send(()).unwrap())
        .unwrap();
    route
        .acknowledge(&source, &follower.resume().unwrap(), None)
        .unwrap();
    let read = |id| {
        home.session(editor)
            .unwrap()
            .replicated_row::<Sheet>(id)
            .unwrap()
            .number
    };
    let next = || {
        wakes.recv_timeout(Duration::from_secs(3)).unwrap();
        let request = route.take_request().unwrap().unwrap();
        follower.respond(&request).unwrap()
    };

    std::thread::scope(|scope| {
        let a = scope.spawn(|| read(first));
        let reply_a = next();
        time.advance(Duration::from_millis(4)).unwrap();
        let b = scope.spawn(|| read(second));
        let reply_b = next();
        // Both slots are held. The third read must be local.
        assert_eq!(read(first), 1);
        assert!(wakes.try_recv().is_err());
        assert_eq!(source.released_rows(), 0);

        // Wait past the old fixed timeout, then advance the authority clock
        // exactly to the first grant's expiry.
        assert_eq!(
            wakes.recv_timeout(Duration::from_millis(550)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        time.advance(Duration::from_millis(6)).unwrap();
        route.answer(&reply_b).unwrap();
        assert_eq!(b.join().unwrap(), 2);
        assert_eq!(source.released_rows(), 1);
        let c = scope.spawn(|| read(second));
        let reply_c = next();
        route.answer(&reply_b).unwrap();
        route.answer(&reply_a).unwrap();
        assert_eq!(a.join().unwrap(), 1);
        assert_eq!(source.released_rows(), 1);
        route.answer(&reply_c).unwrap();
        assert_eq!(c.join().unwrap(), 2);
        assert_eq!(source.released_rows(), 2);
    });
}
