//! What a multi-part offer may resend, resume or refuse: the covered
//! boundary, a receiver restart, a divergent first part, a torn staging
//! header, a refused packing, the lowered admission of a replica, the
//! offer a replica reports while parts are refused or repeated, and when
//! a cursor may confirm an offer in parts whole.

use super::*;
use crate::suite::chunked_wal::{payload, MIB};
use crate::ScriptedMedia;
use worth_store::{HeldParts, ReplicaPoint, ReplicaResume};

/// A replica installed from `store`'s base, with `cursor` acknowledged at
/// its point.
fn follower(store: &Store, disk: &RamDisk) -> (ExportCursor, ReplicaStore, ReplicaPoint) {
    let (mut cursor, base) = export(store);
    let mut replica = open(disk);
    replica
        .install(&base.into_bytes(), [7; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    let start = replica.point().unwrap();
    cursor.resume(start).unwrap();
    (cursor, replica, start)
}

fn commit_wide(store: &Store, seed: u8) -> Vec<u8> {
    let wide = payload(36 * MIB, seed);
    let _ = store
        .commit(&wide, Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    wide
}

fn send(store: &Store, through: u64, cursor: &mut ExportCursor) -> Result<ReplicaTransfer, Error> {
    store
        .covered_range(through)?
        .replica_extension_part(cursor, |_| Ok::<_, Error>(Default::default()))?
        .ok_or(Error::OutsideCoverage)
}

fn staging(disk: &RamDisk) -> Vec<String> {
    RamMedia::new(disk).list("replica-staging").unwrap()
}

#[test]
fn a_cached_part_is_never_sent_past_the_covered_boundary() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    append(&store, 1);
    let (mut cursor, _replica, start) = follower(&store, &RamDisk::new());
    commit_wide(&store, 3);
    let first = send(&store, u64::MAX, &mut cursor).unwrap();
    assert_eq!(first.point().lsn(), start.lsn() + 1);
    // A range that ends at the acknowledged point does not cover the offer.
    assert!(matches!(
        send(&store, start.lsn(), &mut cursor),
        Err(Error::OutsideCoverage)
    ));
    assert_eq!(
        send(&store, u64::MAX, &mut cursor).unwrap().point(),
        first.point()
    );
}

/// A receiver that restarts mid-extension reports only its durable point;
/// the sender resends the offer from its first part.
#[test]
fn a_receiver_restart_mid_extension_resumes_from_its_durable_point() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    append(&store, 1);
    let disk = RamDisk::new();
    let (mut cursor, mut replica, start) = follower(&store, &disk);
    let wide = commit_wide(&store, 4);
    let mut target = start;
    for held in 1..=2 {
        let part = send(&store, u64::MAX, &mut cursor).unwrap();
        target = part.point();
        assert_eq!(receive(&mut replica, &part.into_bytes()).unwrap(), None);
        let staged = ReplicaResume {
            point: target,
            token: [8; 32],
            held: Some(HeldParts {
                parts: held,
                base: false,
            }),
            need: None,
        };
        assert_eq!(replica.staged().unwrap(), Some(staged));
    }
    drop(replica);
    let mut replica = open(&disk);
    assert_eq!(replica.staged().unwrap(), None);
    assert_eq!(replica.point(), Some(start));
    cursor.resume(start).unwrap();
    let mut last = None;
    for _ in 0..3 {
        let part = send(&store, u64::MAX, &mut cursor).unwrap();
        last = receive(&mut replica, &part.into_bytes()).unwrap();
    }
    assert_eq!(last, Some(()));
    assert_eq!(replica.point(), Some(target));
    assert_eq!(replica.staged().unwrap(), None);
    cursor.resume(target).unwrap();
    drop(replica);
    let source = StoreSource::Shared(Arc::new(RamMedia::new(&disk)));
    let (_, records) = ReplicaStore::open(source, config(1), binding()).unwrap();
    assert_eq!(records.last().unwrap().payload(), wide.as_slice());
}

/// An offer whose predecessor is not the replica's durable point
/// quarantines on its first part, before any byte of it stages.
#[test]
fn a_divergent_multi_part_extension_quarantines_on_its_first_part() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    append(&store, 1);
    let disk = RamDisk::new();
    let (mut cursor, mut replica, _) = follower(&store, &disk);
    append(&store, 1);
    let ours = send(&store, u64::MAX, &mut cursor).unwrap().into_bytes();
    assert_eq!(receive(&mut replica, &ours).unwrap(), Some(()));
    // The same base, then a different record at the same position.
    let (fork, _) = open_ram(&RamDisk::new(), config(1));
    append(&fork, 1);
    let (mut other, _) = export(&fork);
    other.resume(other.offered().unwrap()).unwrap();
    let _ = fork
        .commit(b"other history", Durability::StrictFullSync, ())
        .unwrap();
    let theirs = send(&fork, u64::MAX, &mut other).unwrap();
    other.resume(theirs.point()).unwrap();
    commit_wide(&fork, 5);
    let first = send(&fork, u64::MAX, &mut other).unwrap().into_bytes();
    assert_eq!(first[0], 4);
    assert!(matches!(
        receive(&mut replica, &first),
        Err(Error::ArchiveDiverged)
    ));
    assert_eq!(replica.reseed(), Some(ReseedReason::Diverged));
    assert!(staging(&disk).is_empty());
}

/// A crash can leave a staged file shorter than its header: it holds no
/// part, and the sender resumes from the first.
#[test]
fn a_torn_staging_header_holds_no_part() {
    let disk = RamDisk::new();
    let replica = open(&disk);
    let point = ReplicaPoint::from_bytes(&[9; 44]).unwrap();
    let hex: String = [9u8; 32].iter().map(|b| format!("{b:02x}")).collect();
    let name = format!("replica-staging/{hex}.stream");
    for len in [1, 20, 44] {
        let _ = RamMedia::new(&disk).remove(&name);
        RamMedia::new(&disk).append(&name, &vec![3; len]).unwrap();
        assert_eq!(replica.staged_parts(point).unwrap(), 0, "{len}");
    }
}

/// Packing builds the first packet before the cursor records an offer, so
/// a refused offer leaves nothing a resume could confirm and the next
/// request offers it afresh.
#[test]
fn a_refused_offer_leaves_nothing_to_confirm() {
    fn spilled(name: &str) -> bool {
        name.strip_prefix("replica-export/")
            .is_some_and(|leaf| leaf.starts_with(|c: char| c.is_ascii_digit()))
    }
    let disk = RamDisk::new();
    let media =
        ScriptedMedia::new(RamMedia::new(&disk)).failing_once_at_named(MediaOp::Read, spilled, 1);
    let (store, _) = Store::open(media, config(1)).unwrap();
    append(&store, 1);
    let (mut cursor, _replica, start) = follower(&store, &RamDisk::new());
    commit_wide(&store, 6);
    assert!(matches!(
        send(&store, u64::MAX, &mut cursor),
        Err(Error::Media { .. })
    ));
    assert_eq!(
        (cursor.acknowledged(), cursor.offered()),
        (Some(start), None)
    );
    assert!(RamMedia::new(&disk)
        .list("replica-export")
        .unwrap()
        .is_empty());
    let first = send(&store, u64::MAX, &mut cursor).unwrap();
    assert_eq!(cursor.offered(), Some(first.point()));
    // A commit at the protocol ceiling, over all its frames and with its
    // blob closure, always fits one stream.
    assert!(worth_store::ReplicaConfig::default().max_extension_bytes() > 2 << 30);
}

/// A replica imports what its source admitted, whatever its own ceiling.
#[test]
fn a_replica_with_a_lower_admission_ceiling_imports_a_wider_record() {
    let (store, _) = open_ram(&RamDisk::new(), config(1).with_max_commit_bytes(64 << 20));
    append(&store, 1);
    let disk = RamDisk::new();
    let lower = || config(1).with_max_commit_bytes(16 << 20);
    let (mut cursor, base) = export(&store);
    let source = StoreSource::Shared(Arc::new(RamMedia::new(&disk)));
    let (mut replica, _) = ReplicaStore::open(source, lower(), binding()).unwrap();
    replica
        .install(&base.into_bytes(), [7; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    cursor.resume(replica.point().unwrap()).unwrap();
    let wide = payload(32 * MIB, 7);
    let _ = store
        .commit(&wide, Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    let mut last = None;
    for _ in 0..3 {
        let part = send(&store, u64::MAX, &mut cursor).unwrap();
        last = receive(&mut replica, &part.into_bytes()).unwrap();
    }
    assert_eq!(last, Some(()));
    drop(replica);
    let source = StoreSource::Shared(Arc::new(RamMedia::new(&disk)));
    let (_, records) = ReplicaStore::open(source, lower(), binding()).unwrap();
    assert_eq!(records.last().unwrap().payload(), wide.as_slice());
}

/// What a replica reports: the offer it holds a prefix of, and what it
/// resumes from.
fn reported(r: &ReplicaStore) -> (Option<ReplicaResume>, Option<ReplicaResume>) {
    (r.staged().unwrap(), r.resume().unwrap())
}

fn install(r: &mut ReplicaStore, packet: &[u8], token: u8) -> Result<(), Error> {
    r.install(packet, [token; 32], |_| Ok::<_, Error>(()))
}

fn receive_as(r: &mut ReplicaStore, packet: &[u8], token: u8) -> Result<Option<()>, Error> {
    r.receive(packet, [token; 32], |_| Ok(((), Default::default())))
}

/// Only a part that lands moves the offer a replica reports: a part before
/// its turn, a part of another base before its turn, or an earlier part
/// again under another token leaves `staged` and `resume` as they were.
#[test]
fn a_refused_or_repeated_part_leaves_the_reported_offer_unchanged() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    append(&store, 1);
    let (_, packets, base, _) = super::multi_part::wide_base(&store);
    let (fork, _) = open_ram(&RamDisk::new(), config(1));
    append(&fork, 2);
    let (_, other, other_base, _) = super::multi_part::wide_base(&fork);
    assert_ne!(other_base, base);
    let mut replica = open(&RamDisk::new());
    assert!(matches!(
        install(&mut replica, &packets[1], 1),
        Err(Error::OutsideCoverage)
    ));
    assert_eq!(reported(&replica), (None, None));
    for packet in &packets[..2] {
        install(&mut replica, packet, 2).unwrap();
    }
    let held = Some(ReplicaResume {
        point: base,
        token: [2; 32],
        held: Some(HeldParts {
            parts: 2,
            base: true,
        }),
        need: None,
    });
    assert_eq!(reported(&replica), (held.clone(), held.clone()));
    assert!(matches!(
        install(&mut replica, &other[2], 3),
        Err(Error::OutsideCoverage)
    ));
    assert_eq!(reported(&replica), (held.clone(), held.clone()));
    install(&mut replica, &packets[1], 4).unwrap();
    assert_eq!(reported(&replica), (held.clone(), held));
    for packet in &packets[2..] {
        install(&mut replica, packet, 5).unwrap();
    }
    assert_eq!(replica.point(), Some(base));
    let whole = Some(ReplicaResume {
        point: base,
        token: [5; 32],
        held: None,
        need: None,
    });
    assert_eq!(reported(&replica), (None, whole));
}

/// Only a whole offer or the last part of one completes it, and a cursor
/// confirms an offer in parts whole only once that part is sent. A part
/// before its turn stages nothing the replica reports; the replica takes
/// each token as the packet that moved it carried it.
#[test]
fn an_offer_in_parts_is_confirmed_whole_only_after_its_last_part() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    append(&store, 1);
    assert!(export(&store).1.completes());
    let (mut cursor, mut replica, start) = follower(&store, &RamDisk::new());
    let durable = Some(ReplicaResume {
        point: start,
        token: [7; 32],
        held: None,
        need: None,
    });
    commit_wide(&store, 8);
    let first = send(&store, u64::MAX, &mut cursor).unwrap();
    let target = first.point();
    let second = send(&store, u64::MAX, &mut cursor).unwrap();
    assert!(!first.completes() && !second.completes());
    assert!(matches!(cursor.resume(target), Err(Error::OutsideCoverage)));
    assert_eq!(
        (cursor.acknowledged(), cursor.offered()),
        (Some(start), Some(target))
    );
    let (first, second) = (first.into_bytes(), second.into_bytes());
    assert!(matches!(
        receive_as(&mut replica, &second, 1),
        Err(Error::OutsideCoverage)
    ));
    assert_eq!(reported(&replica), (None, durable));
    assert_eq!(receive_as(&mut replica, &first, 2).unwrap(), None);
    assert_eq!(receive_as(&mut replica, &second, 2).unwrap(), None);
    let held = Some(ReplicaResume {
        point: target,
        token: [2; 32],
        held: Some(HeldParts {
            parts: 2,
            base: false,
        }),
        need: None,
    });
    assert_eq!(reported(&replica), (held.clone(), held));
    cursor.resume_part(target, Some(2)).unwrap();
    assert!(matches!(cursor.resume(target), Err(Error::OutsideCoverage)));
    let last = send(&store, u64::MAX, &mut cursor).unwrap();
    assert!(last.completes());
    assert_eq!(
        receive_as(&mut replica, &last.into_bytes(), 3).unwrap(),
        Some(())
    );
    let whole = Some(ReplicaResume {
        point: target,
        token: [3; 32],
        held: None,
        need: None,
    });
    assert_eq!(reported(&replica), (None, whole));
    cursor.resume(target).unwrap();
    assert_eq!(
        (cursor.acknowledged(), cursor.offered()),
        (Some(target), None)
    );
}
