//! A base or extension past one packet travels in ordered parts that the
//! receiver stages on its own media, sweeps on restart and resumes.

use super::*;
use crate::suite::chunked_wal::{payload, MIB};
use worth_store::{BlobId, ReplicaPoint, REPLICA_PART_BYTES};

/// A base holding a 48 MiB blob: four parts.
pub(super) fn wide_base(store: &Store) -> (ExportCursor, Vec<Vec<u8>>, ReplicaPoint, BlobId) {
    let id = store.blobs().put(&payload(48 * MIB, 2)).unwrap();
    let (mut cursor, first) =
        ExportCursor::base_part(store, binding(), request().deployment, |dst, req| {
            let mut parts = dst.begin(req)?;
            let page = parts.page(b"root", &[])?;
            parts.blob(store.blobs().reader(id)?)?;
            parts.finish(
                &store.covered_range(u64::MAX)?,
                BackupCut {
                    through: store.last_lsn().get(),
                    epoch: store.epoch().get(),
                    ..cut()
                },
                page,
            )
        })
        .unwrap();
    let point = first.point();
    let mut packets = vec![first.into_bytes()];
    while let Some(part) = cursor.next_base_part().unwrap() {
        assert_eq!(part.point(), point);
        packets.push(part.into_bytes());
    }
    (cursor, packets, point, id)
}

/// The sender's spilled streams, by name.
fn exported(disk: &RamDisk) -> Vec<String> {
    RamMedia::new(disk).list("replica-export").unwrap()
}

#[test]
fn a_base_past_one_packet_installs_from_parts_and_restarts_cleanly() {
    let source = RamDisk::new();
    let (store, _) = open_ram(&source, config(1));
    append(&store, 1);
    let (mut cursor, packets, point, id) = wide_base(&store);
    assert_eq!(packets.len(), 4);
    // The stream waits on the sender's media, not in its RAM; the scratch
    // archive it was packed from is already gone.
    assert_eq!(exported(&source).len(), 1);
    assert!(packets.iter().all(|p| p[0] == 3));
    assert!(packets
        .iter()
        .all(|p| p.len() <= ReplicaTransfer::MAX_BYTES));
    assert!(packets[0].len() > REPLICA_PART_BYTES);
    let disk = RamDisk::new();
    let mut replica = open(&disk);
    let install =
        |r: &mut ReplicaStore, bytes: &[u8]| r.install(bytes, [7; 32], |_| Ok::<_, Error>(()));
    assert!(matches!(
        install(&mut replica, &packets[1]),
        Err(Error::OutsideCoverage)
    ));
    install(&mut replica, &packets[0]).unwrap();
    install(&mut replica, &packets[0]).unwrap();
    install(&mut replica, &packets[1]).unwrap();
    assert_eq!(
        (replica.point(), replica.staged_parts(point).unwrap()),
        (None, 2)
    );
    drop(replica);
    // Restart sweeps the staged prefix; the sender rewinds to the first part.
    let mut replica = open(&disk);
    assert_eq!(replica.staged_parts(point).unwrap(), 0);
    assert!(RamMedia::new(&disk)
        .list("replica-staging")
        .unwrap()
        .is_empty());
    cursor.resume_part(point, Some(0)).unwrap();
    let resent: Vec<Vec<u8>> = std::iter::from_fn(|| cursor.next_base_part().unwrap())
        .map(ReplicaTransfer::into_bytes)
        .collect();
    assert_eq!(resent, packets);
    for packet in &resent {
        install(&mut replica, packet).unwrap();
    }
    assert_eq!(replica.point(), Some(point));
    assert!(RamMedia::new(&disk)
        .list("replica-staging")
        .unwrap()
        .is_empty());
    install(&mut replica, &packets[2]).unwrap();
    assert_eq!(replica.point(), Some(point));
    cursor.resume(point).unwrap();
    assert!(cursor.next_base_part().unwrap().is_none());
    assert!(exported(&source).is_empty());
    drop(replica);
    let blob = open(&disk).checkpoint().0.read_blob(id).unwrap();
    assert_eq!(blob, payload(48 * MIB, 2));
}

/// A sender that stops with an offer outstanding leaves its spilled stream
/// for its next open to sweep.
#[test]
fn a_reopened_sender_sweeps_streams_its_last_open_spilled() {
    let source = RamDisk::new();
    let (store, _) = open_ram(&source, config(1));
    append(&store, 1);
    let (cursor, ..) = wide_base(&store);
    drop(store);
    assert_eq!(exported(&source).len(), 1);
    let (_store, _) = open_ram(&source, config(1));
    assert!(exported(&source).is_empty());
    drop(cursor);
}

/// A 36 MiB record streams as three extension parts. A power loss tearing
/// the second part loses the staged prefix; the sender resumes from what
/// the receiver reports and the record imports whole.
#[test]
fn an_extension_past_one_packet_resumes_after_a_torn_part() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    append(&store, 1);
    let (mut cursor, base) = export(&store);
    let disk = RamDisk::new();
    let mut replica = open(&disk);
    replica
        .install(&base.into_bytes(), [7; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    let start = replica.point().unwrap();
    let wide = payload(36 * MIB, 6);
    let _ = store
        .commit(&wide, Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    cursor.resume(start).unwrap();
    let send = |cursor: &mut ExportCursor| {
        store
            .covered_range(u64::MAX)
            .unwrap()
            .replica_extension_part(cursor, |_| Ok::<_, Error>(Default::default()))
            .unwrap()
            .unwrap()
    };
    let packets: Vec<ReplicaTransfer> = (0..3).map(|_| send(&mut cursor)).collect();
    let target = packets[0].point();
    let packets: Vec<Vec<u8>> = packets
        .into_iter()
        .map(ReplicaTransfer::into_bytes)
        .collect();
    assert!(packets.iter().all(|p| p[0] == 4));
    // Once every part is out, a further request resends the last one.
    assert_eq!(send(&mut cursor).into_bytes(), packets[2]);
    drop(replica);

    // Staging appends a header, then each part: tear the second part.
    let faulty = RamMedia::with_faults(
        &disk,
        FaultPlan::crash_at(MediaOp::Append, 3, FaultEffect::TornWrite { keep: 1000 }),
    );
    let source = StoreSource::Shared(Arc::new(faulty));
    let (mut replica, _) = ReplicaStore::open(source, config(1), binding()).unwrap();
    assert_eq!(receive(&mut replica, &packets[0]).unwrap(), None);
    assert!(receive(&mut replica, &packets[1]).is_err());
    drop(replica);
    disk.crash();

    let mut replica = open(&disk);
    let held = replica.staged_parts(target).unwrap();
    assert_eq!(held, 0);
    cursor.resume_part(target, Some(held)).unwrap();
    let mut last = None;
    for _ in 0..3 {
        last = receive(&mut replica, &send(&mut cursor).into_bytes()).unwrap();
    }
    assert_eq!(last, Some(()));
    assert_eq!(replica.point(), Some(target));
    assert_eq!(receive(&mut replica, &packets[2]).unwrap(), None);
    cursor.resume(target).unwrap();
    drop(replica);
    let source = StoreSource::Shared(Arc::new(RamMedia::new(&disk)));
    let (replica, records) = ReplicaStore::open(source, config(1), binding()).unwrap();
    assert_eq!(replica.point(), Some(target));
    assert_eq!(records.last().unwrap().payload(), wide.as_slice());
}

/// One step of the trace `ReplicaPartsTrace` replays: `ack` counts points
/// installed past the base and `staged` the parts held of the offer.
fn observe(op: &str, replica: &ReplicaStore, base: ReplicaPoint, offer: ReplicaPoint) -> String {
    let ack = replica.point().unwrap().lsn() - base.lsn();
    let staged = replica.staged_parts(offer).unwrap();
    let int = |n: u64| format!("{{ \"#bigint\": \"{n}\" }}");
    format!(
        "\"op\": \"{op}\", \"ack\": {}, \"staged\": {}",
        int(ack),
        int(u64::from(staged))
    )
}

/// A real sender cursor and replica move a multi-part base and then a
/// three-part extension through a duplicate, a restart that sweeps the
/// staged prefix and a resume from what the replica holds; the observed
/// steps must equal the trace the Quint model replays.
#[test]
fn multi_part_transfer_follows_the_replica_parts_trace() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    append(&store, 1);
    let (mut cursor, packets, base, _) = wide_base(&store);
    let disk = RamDisk::new();
    let mut replica = open(&disk);
    for packet in &packets {
        replica
            .install(packet, [7; 32], |_| Ok::<_, Error>(()))
            .unwrap();
    }
    cursor.resume(base).unwrap();
    let mut steps = vec![observe("base", &replica, base, base)];
    let _ = store
        .commit(&payload(36 * MIB, 6), Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    let send = |cursor: &mut ExportCursor| {
        store
            .covered_range(u64::MAX)
            .unwrap()
            .replica_extension_part(cursor, |_| Ok::<_, Error>(Default::default()))
            .unwrap()
            .unwrap()
    };
    let first = send(&mut cursor);
    let offer = first.point();
    let first = first.into_bytes();
    assert_eq!(receive(&mut replica, &first).unwrap(), None);
    steps.push(observe("part", &replica, base, offer));
    assert_eq!(receive(&mut replica, &first).unwrap(), None);
    steps.push(observe("duplicate", &replica, base, offer));
    drop(replica);
    let mut replica = open(&disk);
    steps.push(observe("restart", &replica, base, offer));
    cursor
        .resume_part(offer, Some(replica.staged_parts(offer).unwrap()))
        .unwrap();
    assert_eq!(
        receive(&mut replica, &send(&mut cursor).into_bytes()).unwrap(),
        None
    );
    steps.push(observe("resume", &replica, base, offer));
    assert_eq!(
        receive(&mut replica, &send(&mut cursor).into_bytes()).unwrap(),
        None
    );
    steps.push(observe("part", &replica, base, offer));
    let last = send(&mut cursor).into_bytes();
    assert_eq!(receive(&mut replica, &last).unwrap(), Some(()));
    assert_eq!(replica.point(), Some(offer));
    steps.push(observe("install", &replica, base, offer));
    cursor.resume(offer).unwrap();

    let meta = |i: usize| format!("{{ \"#meta\": {{ \"index\": {i} }}");
    let states: Vec<String> = std::iter::once(format!("    {} }}", meta(0)))
        .chain(
            steps
                .iter()
                .enumerate()
                .map(|(i, step)| format!("    {}, {step} }}", meta(i + 1))),
        )
        .collect();
    let source = "crates/worth-store/tests/suite/backup/archive/replica/multi_part.rs";
    let observed = format!(
        "{{\n  \"#meta\": {{ \"format\": \"ITF\", \"source\": \"{source}\" }},\n  \
         \"vars\": [\"s\"],\n  \"states\": [\n{}\n  ]\n}}\n",
        states.join(",\n")
    );
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proofs/quint/store/replica_parts.itf.json"
    );
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        std::fs::write(path, &observed).unwrap();
    } else {
        let expected = std::fs::read_to_string(path).unwrap();
        assert_eq!(observed, expected.replace("\r\n", "\n"));
    }
}
