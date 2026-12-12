use std::{
    future::Future,
    sync::mpsc,
    task::{Context, Poll, Waker},
    time::Duration,
};
use worth_exec::PacketLane;

#[test]
fn cancelled_quorum_round_releases_its_waiting_packet_immediately() {
    let (release, hold) = mpsc::channel();
    let (started, calls) = mpsc::channel();
    let limit = Duration::from_secs(3);
    let lane = PacketLane::start(move |data| {
        started.send(data.to_vec()).ok()?;
        if data == [1] {
            hold.recv_timeout(limit).ok()?;
        }
        Some(data.to_vec())
    })
    .unwrap();
    let mut cx = Context::from_waker(Waker::noop());
    let mut first = Box::pin(lane.exchange(vec![1]));
    assert!(first.as_mut().poll(&mut cx).is_pending());
    assert_eq!(calls.recv_timeout(limit).unwrap(), [1]);
    drop(first);
    let mut queued = Box::pin(lane.exchange(vec![2]));
    assert!(queued.as_mut().poll(&mut cx).is_pending());
    // A live waiter cannot be displaced.
    assert_eq!(
        Box::pin(lane.exchange(vec![3])).as_mut().poll(&mut cx),
        Poll::Ready(None)
    );
    drop(queued);
    let mut live = Box::pin(lane.exchange(vec![4]));
    assert!(live.as_mut().poll(&mut cx).is_pending());
    release.send(()).unwrap();
    assert_eq!(calls.recv_timeout(limit).unwrap(), [4]);
}
