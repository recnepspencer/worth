//! Availability when a transport can carry only bounded packets.
use super::*;
use std::sync::Arc;
use worth_store::{StoreSource, Voter};

/// Two voters on a link that carries small packets but not a large one,
/// as a two second budget does on a slow network. The third is down.
#[test]
fn an_entry_too_large_for_the_link_does_not_block_every_later_election() {
    const LINK: usize = 64 << 10;
    let start = |key| {
        ClusterStore::start(
            StoreSource::Shared(Arc::new(RamMedia::new(&RamDisk::new()))),
            config(7),
            member(key),
            true,
        )
        .unwrap()
    };
    let b = Arc::new(Voter::new(start(B), Arc::new(|_, _| None)).unwrap());
    let far = b.clone();
    let a = Voter::new(
        start(A),
        Arc::new(move |peer, bytes: &[u8]| {
            if peer != B || bytes.len() > LINK {
                return None;
            }
            far.receive(A, bytes, &|| false).ok()
        }),
    )
    .unwrap();
    let t = a.elect().unwrap();
    let p = a
        .propose(&t, a.status().unwrap().last_durable, 1, b"barrier", &[])
        .unwrap();
    assert!(matches!(
        a.propose(&t, p.point(), 2, &vec![7; 2 * LINK], &[]),
        Err(Error::TooLarge { .. })
    ));
    assert_eq!(a.status().unwrap().last_durable, p.point());
    let kept = a.propose(&t, p.point(), 2, b"still writable", &[]).unwrap();
    assert_eq!(kept.point().lsn, 2);
    for _ in 0..3 {
        // B is behind, so only A can win.
        let t = a.elect().unwrap();
        let last = a.status().unwrap().last_durable;
        if a.propose(&t, last, 3, b"barrier", &[]).is_ok() {
            return;
        }
    }
    panic!(
        "two healthy voters can never commit again: {:?}",
        a.status()
    );
}
