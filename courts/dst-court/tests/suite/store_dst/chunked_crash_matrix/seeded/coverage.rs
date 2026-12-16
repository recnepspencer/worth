//! What a seeded run met, counted from the media and the wire rather than
//! from what it drew: chunked records found as `Begin` frames on the WAL
//! segments, faults fired inside a commit (not only in its open), and
//! replica transfers offered in more than one part. A matrix that met none
//! of one of them fails, so a sweep can never pass vacuously.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Mutex;

use dst_court::Matrix;
use worth_query_host::RamDisk;

use super::super::run_matrix;
use super::super::world::wal;
use super::World;

/// The kind byte of a chunked record's first WAL frame.
const KIND_CHUNK_BEGIN: u8 = 3;
/// Bytes of a WAL segment's header, before its first frame.
const SEGMENT_HEADER: usize = 40;
/// Bytes of a frame's header: length, CRC, LSN, epoch, kind and padding.
const FRAME_HEADER: usize = 24;

/// Counts over one seed or a whole matrix.
#[derive(Clone, Copy, Debug, Default)]
pub struct Coverage {
    /// Chunked commits the home acknowledged.
    pub chunked: usize,
    /// Distinct `Begin` frames found on the WAL media after them.
    pub begins: usize,
    /// Faults that fired inside an open.
    pub open_faults: usize,
    /// Faults that fired inside a commit, after a clean open.
    pub commit_faults: usize,
    /// Cut commits whose fault never fired.
    pub unfired: usize,
    /// Replica transfers shipped in parts, base or tail.
    pub multipart: usize,
    /// Part packets they took.
    pub parts: usize,
}

impl Coverage {
    fn add(&mut self, other: Self) {
        self.chunked += other.chunked;
        self.begins += other.begins;
        self.open_faults += other.open_faults;
        self.commit_faults += other.commit_faults;
        self.unfired += other.unfired;
        self.multipart += other.multipart;
        self.parts += other.parts;
    }
}

impl fmt::Display for Coverage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} chunked commits, {} KIND_CHUNK_BEGIN frames on the WAL media, \
             {} in-commit faults, {} in-open faults, {} unfired cuts, \
             {} multipart transfers in {} parts",
            self.chunked,
            self.begins,
            self.commit_faults,
            self.open_faults,
            self.unfired,
            self.multipart,
            self.parts
        )
    }
}

/// Every `Begin` frame on `disk`'s WAL segments, by epoch and LSN.
pub fn begin_frames(disk: &RamDisk) -> BTreeSet<(u32, u64)> {
    let mut begins = BTreeSet::new();
    for (_, bytes) in wal(disk) {
        let mut at = SEGMENT_HEADER;
        while at + FRAME_HEADER <= bytes.len() {
            let word = |from: usize, len: usize| {
                bytes[from..from + len]
                    .iter()
                    .rev()
                    .fold(0_u64, |acc, &b| (acc << 8) | u64::from(b))
            };
            let len = word(at, 4) as usize;
            if len == 0 || at + FRAME_HEADER + len > bytes.len() {
                break;
            }
            if bytes[at + 20] == KIND_CHUNK_BEGIN {
                begins.insert((word(at + 16, 4) as u32, word(at + 8, 8)));
            }
            at += FRAME_HEADER + len;
        }
    }
    begins
}

impl World {
    /// Counts the chunked commit just acknowledged: its `Begin` frame is on
    /// the WAL media, under an LSN no earlier chunked commit used.
    pub(super) fn landed_chunked(&mut self) {
        let found = begin_frames(&self.disk);
        let fresh = found.difference(&self.begins).count();
        assert!(
            fresh > 0,
            "a chunked commit leaves a Begin frame on the log"
        );
        self.begins.extend(found);
        self.chunked = self.chunked.saturating_sub(1);
        self.coverage.chunked += 1;
        self.coverage.begins += fresh;
    }
}

/// Runs `matrix` over seeded worlds meeting `chunked(seed)` chunked commits
/// of at least `floor` bytes, then fails unless the runs together met a
/// chunked record on the log, a fault inside a commit and a multipart
/// transfer.
pub fn sweep_seeds(matrix: &Matrix, chunked: impl Fn(u64) -> usize, floor: usize) -> Coverage {
    let total = Mutex::new(Coverage::default());
    let executed = run_matrix(matrix, |seed, steps, trace| {
        let met = World::new(seed, chunked(seed), floor).run(steps, trace);
        total.lock().expect("the tally").add(met);
    });
    let total = total.into_inner().expect("the tally");
    eprintln!("{}: {total}", executed.name);
    if std::env::var_os("WORTH_DST_SEED").is_some() {
        // A replay of one seed reports what it met; the matrix gates it.
        return total;
    }
    assert!(
        total.chunked > 0 && total.begins >= total.chunked,
        "{total}"
    );
    assert!(total.commit_faults > 0, "{total}");
    assert!(
        total.multipart > 0 && total.parts > total.multipart,
        "{total}"
    );
    total
}
