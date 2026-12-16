//! Records past one WAL frame: chunk layout, admission, crashes, corruption
//! and every reader of the log.

mod corruption;
mod crashes;
mod layout;
mod thresholds;

use worth_store::{crc32c, Media, RamDisk, RamMedia};

pub const WAL: &str = "wal/0000000000000001.wal";
pub const MIB: usize = 1 << 20;
pub const FRAME_LIMIT: usize = 16 * MIB;
pub const SLICE: usize = 4 * MIB;

/// A cheap, position-dependent payload: a misplaced slice changes it.
pub fn payload(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| ((i as u32).wrapping_mul(2_654_435_761) >> 24) as u8 ^ seed)
        .collect()
}

pub fn is_wal(name: &str) -> bool {
    name.starts_with("wal/")
}

/// One frame of a segment, as its header declares it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Frame {
    pub start: usize,
    pub len: usize,
    pub lsn: u64,
    pub epoch: u32,
    pub kind: u8,
}

impl Frame {
    pub fn end(self) -> usize {
        self.start + 24 + self.len
    }
}

/// Walks the frames behind a segment header.
pub fn frames(segment: &[u8]) -> Vec<Frame> {
    let mut at = 40;
    let mut found = Vec::new();
    while at + 24 <= segment.len() {
        let h = &segment[at..at + 24];
        let frame = Frame {
            start: at,
            len: u32::from_le_bytes(h[..4].try_into().unwrap()) as usize,
            lsn: u64::from_le_bytes(h[8..16].try_into().unwrap()),
            epoch: u32::from_le_bytes(h[16..20].try_into().unwrap()),
            kind: h[20],
        };
        found.push(frame);
        at = frame.end();
    }
    found
}

pub fn kinds(segment: &[u8]) -> Vec<u8> {
    frames(segment).iter().map(|f| f.kind).collect()
}

/// A frame with a fresh, valid CRC32C over `fields || payload`.
pub fn sealed_frame(lsn: u64, epoch: u32, kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut covered = Vec::with_capacity(16 + payload.len());
    covered.extend_from_slice(&lsn.to_le_bytes());
    covered.extend_from_slice(&epoch.to_le_bytes());
    covered.extend_from_slice(&[kind, 0, 0, 0]);
    covered.extend_from_slice(payload);
    let mut frame = Vec::with_capacity(24 + payload.len());
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(&crc32c(&covered).to_le_bytes());
    frame.extend_from_slice(&covered);
    frame
}

/// Re-seals `frame` (a whole frame) under another epoch or kind.
pub fn reseal(frame: &[u8], epoch: u32, kind: u8) -> Vec<u8> {
    let lsn = u64::from_le_bytes(frame[8..16].try_into().unwrap());
    sealed_frame(lsn, epoch, kind, &frame[24..])
}

/// Appends raw bytes to a segment and makes them durable, as a writer that
/// bypassed the store would.
pub fn append_durably(disk: &RamDisk, name: &str, bytes: &[u8]) {
    let media = RamMedia::new(disk);
    media.append(name, bytes).unwrap();
    media.sync(name, worth_store::SyncStrength::Full).unwrap();
}

/// A log holding one durable `seed` record.
pub fn seeded() -> RamDisk {
    let disk = RamDisk::new();
    let (store, _) = crate::open_ram(&disk, crate::config(1));
    let _ = store
        .commit(b"seed", worth_store::Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    disk
}

/// A seeded log behind which `record` landed whole but was never synced:
/// the process exited at the WAL sync that would have acknowledged it.
pub fn landed_unsynced(record: &[u8]) -> RamDisk {
    // Opening syncs the active segment too; stop at the first sync after.
    for nth in 1..16 {
        let disk = seeded();
        let media = crate::ScriptedMedia::new(RamMedia::new(&disk)).stopping_at_named(
            worth_store::MediaOp::Sync,
            is_wal,
            nth,
            None,
        );
        let Ok((store, _)) = worth_store::Store::open(media, crate::config(1)) else {
            continue;
        };
        assert!(store
            .commit(record, worth_store::Durability::StrictFullSync, ())
            .is_err());
        return disk;
    }
    panic!("no WAL sync followed the record");
}

/// Chunk sequences, every frame of them checksummed, that the reassembly
/// rejects: an orphan `Cont`, an orphan `End`, and a `Begin` followed by a
/// `Cont` that skips an index. `begin` is the role's `Begin` kind: 3 for a
/// standalone log, 6 for a voter's.
pub fn broken_sequences(lsn: u64, epoch: u32, begin: u8) -> Vec<Vec<u8>> {
    let (cont, end) = (begin + 1, begin + 2);
    let slice = payload(SLICE, 7);
    let indexed = |index: u32, rest: &[u8]| [&index.to_le_bytes()[..], rest].concat();
    let mut head = Vec::with_capacity(16 + SLICE);
    head.extend_from_slice(&((17 * MIB) as u64).to_le_bytes());
    head.extend_from_slice(&5u32.to_le_bytes());
    head.extend_from_slice(&0u32.to_le_bytes());
    head.extend_from_slice(&slice);
    let digest_and_slice = [&[0; 32][..], &slice[..16]].concat();
    vec![
        sealed_frame(lsn, epoch, cont, &indexed(1, &slice)),
        sealed_frame(lsn, epoch, end, &indexed(4, &digest_and_slice)),
        [
            sealed_frame(lsn, epoch, begin, &head),
            sealed_frame(lsn, epoch, cont, &indexed(3, &slice)),
        ]
        .concat(),
    ]
}
