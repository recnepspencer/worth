//! A cluster entry past one WAL frame travels, commits, fails over and
//! survives a trim of the private suffix right behind it, whether that
//! suffix shares the record's segment or starts the next one. A voter
//! reopened under a lower admission ceiling still recovers, follows and
//! archives an entry it could no longer admit as a standalone commit.

use super::*;
use crate::suite::acknowledged_wal::image;
use crate::suite::chunked_wal::{
    append_durably, broken_sequences, frames, payload, sealed_frame, Frame, MIB, SLICE,
};
use worth_store::Media;

const LARGE_SEGMENT: u64 = 64 << 20;

fn provision(disk: &Disks, key: MemberKey, settings: StoreConfig) -> ClusterStore {
    ClusterStore::provision(disk.media(), disk.witness(), settings, member(key)).unwrap()
}
fn reopen_with(disk: &Disks, key: MemberKey, settings: StoreConfig) -> ClusterStore {
    ClusterStore::open(disk.media(), disk.witness(), settings, member(key)).unwrap()
}

/// Every WAL segment on `disk`, in segment order, with its frames.
fn segments(disk: &Disks) -> Vec<(String, Vec<u8>, Vec<Frame>)> {
    let mut names = disk.media().list("wal").unwrap();
    names.sort();
    names
        .into_iter()
        .map(|name| {
            let name = format!("wal/{name}");
            let bytes = disk.data.contents(&name).unwrap();
            let found = frames(&bytes);
            (name, bytes, found)
        })
        .collect()
}
fn wal_kinds(disk: &Disks) -> Vec<u8> {
    segments(disk)
        .iter()
        .flat_map(|(_, _, found)| found.iter().map(|frame| frame.kind))
        .collect()
}
/// The segment holding `lsn`, and that LSN's frames within it.
fn locate(disk: &Disks, lsn: u64) -> (String, Vec<Frame>) {
    segments(disk)
        .into_iter()
        .find_map(|(name, _, found)| {
            let own: Vec<Frame> = found.into_iter().filter(|f| f.lsn == lsn).collect();
            (!own.is_empty()).then_some((name, own))
        })
        .unwrap_or_else(|| panic!("no segment holds LSN {lsn}"))
}

/// The scenario under one segment size: returns, for the old leader, the
/// chunked record's frames, the private successor's segment and frame
/// before the trim, and the replacing entry's segment and frame after it.
fn trim_behind_a_chunked_entry(segment_bytes: u64) -> TrimEvidence {
    let settings = settings().with_segment_bytes(segment_bytes);
    let (left, right) = (Disks::default(), Disks::default());
    let mut a = provision(&left, A, settings.clone());
    let mut b = provision(&right, B, settings.clone());
    let mut c = provision(&Disks::default(), C, settings.clone());
    let t = elect(&mut a, &mut b);
    let wide = payload(20 * MIB, 4);
    let point = a.barrier(&t, 1, &wide, &[]).unwrap();
    agree(&mut a, &mut b, &t);
    c.append(A, &a.replicate(&t, 0).unwrap()).unwrap();
    // The 53-byte cluster envelope rides in the record: six cluster chunks.
    let chunks = (wide.len() + 53).div_ceil(SLICE);
    let expected: Vec<u8> = std::iter::once(6)
        .chain(std::iter::repeat_n(7, chunks - 2))
        .chain(std::iter::once(8))
        .collect();
    for disk in [&left, &right] {
        let kinds = wal_kinds(disk);
        assert!(kinds.windows(chunks).any(|w| w == expected), "{kinds:?}");
        assert!(
            kinds.iter().all(|&k| [2, 6, 7, 8].contains(&k)),
            "{kinds:?}"
        );
    }
    // A private successor on the old leader, never replicated.
    let private = a.publish(&t, 2, b"private", &[]).unwrap();
    assert_eq!(private.lsn, point.lsn + 1);
    let (record_segment, record) = locate(&left, point.lsn);
    assert_eq!(record.len(), chunks);
    let (private_segment, private_frames) = locate(&left, private.lsn);
    let [private_frame] = private_frames[..] else {
        panic!("{private_frames:?}")
    };
    // The heartbeat window expires on every member.
    for member in [&mut a, &mut b, &mut c] {
        member.step_down();
    }
    let next = elect(&mut b, &mut c);
    assert_eq!(b.committed_record(point.lsn).unwrap(), wide);
    assert_eq!(c.committed_record(point.lsn).unwrap(), wide);
    let successor = b.barrier(&next, 3, b"successor", &[]).unwrap();
    // The new leader's entry replaces the private suffix just behind the
    // chunked record and leaves the record whole.
    assert_eq!(successor.lsn, private.lsn);
    agree(&mut b, &mut a, &next);
    assert_eq!(a.status().unwrap().committed, successor);
    left.crash();
    drop(a);
    let a = reopen_with(&left, A, settings.clone());
    assert_eq!(a.status().unwrap().last_durable, successor);
    assert_eq!(a.committed_record(point.lsn).unwrap(), wide);
    assert_eq!(a.committed_record(successor.lsn).unwrap(), b"successor");
    assert!(wal_kinds(&left).windows(chunks).any(|w| w == expected));
    let (replaced_segment, replaced_frames) = locate(&left, successor.lsn);
    let [replaced] = replaced_frames[..] else {
        panic!("{replaced_frames:?}")
    };
    let replaced_bytes = left.data.contents(&replaced_segment).unwrap();
    drop(b);
    right.crash();
    let b = reopen_with(&right, B, settings);
    assert_eq!(b.committed_record(point.lsn).unwrap(), wide);
    TrimEvidence {
        record_segment,
        record,
        private_segment,
        private_frame,
        replaced_segment,
        replaced,
        replaced_bytes,
    }
}

struct TrimEvidence {
    record_segment: String,
    record: Vec<Frame>,
    private_segment: String,
    private_frame: Frame,
    replaced_segment: String,
    replaced: Frame,
    replaced_bytes: Vec<u8>,
}

#[test]
fn a_trim_behind_a_chunked_entry_in_its_own_segment_cuts_at_its_wire_end() {
    let seen = trim_behind_a_chunked_entry(LARGE_SEGMENT);
    let wire_end = seen.record.last().unwrap().end();
    // Same-segment offset math: the private successor sits right behind
    // the record's `End`, inside the record's segment.
    assert_eq!(seen.private_segment, seen.record_segment);
    assert_eq!(seen.private_frame.start, wire_end);
    // The trim cut at the record's wire end, not at a frame inside it:
    // the replacement starts exactly there and ends the segment.
    assert_eq!(seen.replaced_segment, seen.record_segment);
    assert_eq!(seen.replaced.start, wire_end);
    assert_eq!(seen.replaced.end(), seen.replaced_bytes.len());
    let body = &seen.replaced_bytes[seen.replaced.start + 24..seen.replaced.end()];
    assert!(body.ends_with(b"successor"), "the private bytes are gone");
}

#[test]
fn a_trim_behind_a_chunked_entry_that_owns_its_segment_drops_the_next_segment() {
    let seen = trim_behind_a_chunked_entry(4096);
    assert_ne!(seen.private_segment, seen.record_segment);
    assert_eq!(seen.private_frame.start, 40);
    assert_eq!(seen.replaced_segment, seen.private_segment);
    assert_eq!(seen.replaced.start, 40);
    assert_eq!(seen.replaced.end(), seen.replaced_bytes.len());
}

/// The admission ceiling governs local standalone commits only: a voter
/// reopened below an entry it already holds still recovers it, a follower
/// below it still appends it, and the archive hold still re-reads it.
#[test]
fn a_voter_reopened_below_an_entry_still_recovers_follows_and_archives_it() {
    let roomy = settings()
        .with_segment_bytes(LARGE_SEGMENT)
        .with_max_commit_bytes(64 << 20);
    let lowered = roomy.clone().with_max_commit_bytes(16 << 20);
    let (left, right) = (Disks::default(), Disks::default());
    let mut a = provision(&left, A, roomy.clone());
    let mut b = provision(&right, B, roomy);
    let t = elect(&mut a, &mut b);
    let wide = payload(32 * MIB, 9);
    let point = a.barrier(&t, 1, &wide, &[]).unwrap();
    let packet = a.replicate(&t, 0).unwrap();
    // The follower restarts under the lower ceiling before the entry lands.
    drop(b);
    let mut b = reopen_with(&right, B, lowered.clone());
    let ack = b.append(A, &packet).unwrap();
    assert_eq!(ack.point(), Some(point));
    assert_eq!(a.commit(&t, B, ack).unwrap().point(), point);
    b.append(A, &a.heartbeat(&t, point.lsn).unwrap()).unwrap();
    assert_eq!(b.committed_record(point.lsn).unwrap(), wide);
    // Both voters cold-reopen under the lower ceiling.
    for (disk, key, store) in [(&left, A, a), (&right, B, b)] {
        drop(store);
        disk.crash();
        let mut voter = reopen_with(disk, key, lowered.clone());
        assert_eq!(voter.status().unwrap().last_durable, point);
        assert_eq!(voter.committed_record(point.lsn).unwrap(), wide);
        let (_, record) = locate(disk, point.lsn);
        assert_eq!(record.len(), (wide.len() + 53).div_ceil(SLICE));
        // Enrolling rebuilds the hold by re-reading every retained entry,
        // the 32 MiB one included; the verified prefix then covers it.
        voter.enroll_archive(u64::MAX).unwrap();
        voter.acknowledge_archive(point).unwrap();
        drop(voter);
        let voter = reopen_with(disk, key, lowered.clone());
        assert_eq!(voter.committed_record(point.lsn).unwrap(), wide);
    }
}

/// In a voter's log, a checksummed standalone (or unknown) frame hidden
/// behind a cluster chunk sequence the reassembly rejects is corruption.
#[test]
fn a_frame_of_another_role_behind_a_broken_cluster_chunk_sequence_refuses_reopen() {
    for case in 0..3 {
        for kind in [1, 3, 4, 5, 9] {
            let disk = Disks::default();
            let mut a = create(&disk, A);
            let t = elect(&mut a, &mut node(B));
            let point = a.barrier(&t, 1, b"seed", &[]).unwrap();
            drop(a);
            let (name, own) = locate(&disk, point.lsn);
            let epoch = own[0].epoch;
            let broken = &broken_sequences(point.lsn + 1, epoch, 6)[case];
            append_durably(&disk.data, &name, broken);
            let foreign = sealed_frame(point.lsn + 2, epoch, kind, &[0; 40]);
            append_durably(&disk.data, &name, &foreign);
            let before = image(&disk.data, "");
            let refused = ClusterStore::open(disk.media(), disk.witness(), settings(), member(A));
            assert!(
                matches!(
                    refused,
                    Err(Error::Corrupt {
                        reason: "frame kind disagrees with store role",
                        ..
                    })
                ),
                "case {case}, kind {kind}: {:?}",
                refused.err()
            );
            assert_eq!(image(&disk.data, ""), before, "case {case}, kind {kind}");
        }
    }
}
