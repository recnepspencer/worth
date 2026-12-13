use super::{office, TTL};

#[test]
fn the_driver_tracks_the_lease_successor_without_issuing_a_send() {
    let o = office();
    let mut work = o.home.home_work(|| {}).unwrap();
    let mut turn = || {
        assert!(work.advance(|| Ok(None), || Ok(None)).unwrap().is_empty());
        work.next_wake().unwrap().get()
    };
    let maintenance = turn();
    let grant = o.acquire(None).unwrap();
    let end = u64::try_from(grant.expires_at.unix_micros()).unwrap();
    assert_eq!(turn(), end);
    o.time.advance(TTL).unwrap();
    assert_eq!(turn(), end);
    assert_eq!(turn(), maintenance);
    assert_eq!(o.state(), Some(grant));
}
