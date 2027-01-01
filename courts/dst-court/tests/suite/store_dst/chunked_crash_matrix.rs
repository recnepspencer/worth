//! One 28 MiB home commit cut by power loss at every boundary of its log.
//! The commit inserts a solid whose shell the home keeps outside its row,
//! so its blob is flushed first, and plates whose labels the row holds in
//! place, adding up to one WAL record of seven chunks (`Begin`, five
//! `Cont`s, `End`). A dry run on recording media finds the operation each
//! cut names; each case then checks the log on the disk matches the cut.
//!
//! Cut anywhere from the first chunk to the sync after the last, the home
//! reopens without a corruption error, its head, rows and WAL bit-identical
//! to the tip before the commit; recovery cuts a torn tail for every cut
//! that landed bytes of a chunk. Cut after the blob flush but before the
//! log, nothing is torn, and reclamation removes all of the orphaned
//! shell, leaving the blobs of a twin that never tried the commit.

mod cost;
mod recorder;
mod seeded;
mod world;

use dst_court::Matrix;
use worth_query_host::{CommitId, Home, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::ReclaimLimits;

use super::run_matrix;
use worth_store::{BlobInventory, FaultEffect, FaultPlan, MediaOp, Store, StoreConfig};

use recorder::{Log, Logged, Recorder};
use seeded::sweep_seeds;
use world::{edit, open, seed, solid, wal, Crashes, Seed, HOME, MIB, SLICE};

/// Bytes of in-place labels the commit writes: with its row framing, one
/// record of more than six slices and at most seven.
const PLATES: usize = 26 * MIB;
/// The solid the commit writes, kept outside its row.
const SHELL: usize = MIB;

/// Where in the commit's log a cut lands.
#[derive(Clone, Copy, Debug)]
enum At {
    /// The `chunk`-th WAL append (from 0), `keep` of its bytes landing.
    Chunk { chunk: usize, keep: Keep },
    /// The WAL sync after the `End` chunk, which never happens.
    SyncAfterEnd,
    /// The first WAL append, which never happens: the blob is flushed.
    BeforeLog,
}

#[derive(Clone, Copy, Debug)]
enum Keep {
    Bytes(usize),
    Half,
    Whole,
}

/// What a dry run of the commit asked of the media.
struct Plan {
    log: Vec<Logged>,
    /// Indices into `log` of the commit's WAL appends.
    chunks: Vec<usize>,
    /// Index into `log` of the commit's first WAL append.
    first: usize,
    /// Index into `log` of the WAL sync after the `End` chunk.
    sync: usize,
}

impl Plan {
    /// How many `op`s the handle has counted through `index`.
    fn nth(&self, op: MediaOp, index: usize) -> u64 {
        (self.log[..=index].iter().filter(|l| l.op == op).count()) as u64
    }

    fn fault(&self, at: At) -> FaultPlan {
        match at {
            At::Chunk { chunk, keep } => {
                let index = self.chunks[chunk];
                let len = self.log[index].len;
                let keep = match keep {
                    Keep::Bytes(bytes) => bytes,
                    Keep::Half => len / 2,
                    Keep::Whole => len,
                };
                let nth = self.nth(MediaOp::Append, index);
                FaultPlan::crash_at(MediaOp::Append, nth, FaultEffect::TornWrite { keep })
            }
            At::SyncAfterEnd => FaultPlan::crash_at(
                MediaOp::Sync,
                self.nth(MediaOp::Sync, self.sync),
                FaultEffect::CrashBefore,
            ),
            At::BeforeLog => FaultPlan::crash_at(
                MediaOp::Append,
                self.nth(MediaOp::Append, self.first),
                FaultEffect::CrashBefore,
            ),
        }
    }
}

/// The commit every case cuts, written by the seed's engineer.
fn commit(home: &Home<Crashes>, seed: &Seed) -> (CommitId, bool) {
    let session = home.session(seed.who).expect("a session");
    let head = session.pin().expect("a pin").commit();
    let landed = edit(
        &session,
        world::InsertCutCommit {
            shell_len: SHELL as u32,
            plates_bytes: PLATES as u32,
        },
    );
    (head, landed.is_ok())
}

/// A dry run of the commit on a seeded disk, whose log shows the chunk
/// layout every cut relies on.
fn dry_run() -> Plan {
    let disk = RamDisk::new();
    let seed = seed(&disk);
    let log = Log::default();
    let home = open(Recorder {
        inner: RamMedia::new(&disk),
        log: log.clone(),
    });
    let start = log.len();
    assert!(commit(&home, &seed).1, "the dry run commits");
    let log = log.entries();
    let wal = |l: &Logged| l.name.starts_with("wal/");
    let appended: Vec<usize> = (start..log.len())
        .filter(|&i| log[i].op == MediaOp::Append && wal(&log[i]))
        .collect();
    // The open's deferred incarnation record goes first, in the same sync.
    let begin = appended
        .iter()
        .position(|&i| log[i].len == 24 + 16 + SLICE)
        .expect("a Begin chunk");
    let chunks = appended[begin..].to_vec();
    let lens: Vec<usize> = chunks.iter().map(|&i| log[i].len).collect();
    assert_eq!(lens.len(), 7, "one record of seven chunks: {lens:?}");
    assert_eq!(lens[0], 24 + 16 + SLICE, "{lens:?}");
    assert!(
        lens[1..6].iter().all(|&len| len == 24 + 4 + SLICE),
        "{lens:?}"
    );
    assert!(lens[6] > 24 + 36 && lens[6] <= 24 + 36 + SLICE, "{lens:?}");
    let first = appended[0];
    let blob_synced =
        (start..first).any(|i| log[i].op == MediaOp::Sync && log[i].name.starts_with("blobs/"));
    assert!(blob_synced, "the shell is flushed before the log");
    let sync = (chunks[6]..log.len())
        .find(|&i| log[i].op == MediaOp::Sync && wal(&log[i]))
        .expect("the log is synced after its last chunk");
    Plan {
        log,
        first,
        chunks,
        sync,
    }
}

/// What the store holds of blobs on `disk`, read by a bare store.
fn inventory(disk: &RamDisk) -> BlobInventory {
    let config = StoreConfig::new(HOME).with_max_commit_bytes(64 << 20);
    let (store, _) = Store::open(RamMedia::new(disk), config).expect("the store opens");
    store.blobs().inventory().expect("the inventory")
}

/// What a cut leaves: its disk, the seed state, the torn bytes recovery cut
/// and the home reopened on it, which has not checkpointed since.
struct Cut {
    disk: RamDisk,
    seed: Seed,
    truncated: u64,
    home: Home<Crashes>,
}

/// Cuts the commit at `at` and checks the reopened home holds the tip it
/// was written on, bit for bit.
fn cut(at: At) -> Cut {
    let plan = dry_run();
    let disk = RamDisk::new();
    let seed = seed(&disk);
    let before = wal(&disk);
    let crashes = disk.crashes();
    let home = open(RamMedia::with_faults(&disk, plan.fault(at)));
    let (head, landed) = commit(&home, &seed);
    assert!(!landed, "{at:?} cuts the commit");
    assert_eq!(disk.crashes(), crashes + 1, "{at:?} fires once");
    drop(home);
    disk.crash();
    if let At::Chunk { chunk, keep } = at {
        landed_torn(&plan, &disk, chunk, keep);
    }
    let config = StoreConfig::new(HOME).with_max_commit_bytes(64 << 20);
    let (store, recovery) = Store::open(RamMedia::new(&disk), config).expect("no corruption");
    let truncated = recovery.report().truncated_bytes;
    drop(store);
    assert_eq!(
        wal(&disk),
        before,
        "{at:?}: the log is the tip's, byte for byte"
    );
    let home = open(RamMedia::new(&disk));
    let session = home.session(seed.who).expect("a session");
    let pinned = session.pin().expect("a pin");
    assert_eq!(pinned.commit(), head, "{at:?}: the head is the tip's");
    for (id, row) in &seed.plates {
        assert_eq!(&pinned.row(*id).expect("the row"), row);
    }
    for (id, row) in &seed.solids {
        assert_eq!(&pinned.row(*id).expect("the row"), row);
    }
    drop(pinned);
    drop(session);
    Cut {
        disk,
        seed,
        truncated,
        home,
    }
}

/// The cut chunk's first bytes end the log on the disk: its header names
/// its payload's length and, once that much landed, its kind.
fn landed_torn(plan: &Plan, disk: &RamDisk, chunk: usize, keep: Keep) {
    let len = plan.log[plan.chunks[chunk]].len;
    let keep = match keep {
        Keep::Bytes(bytes) => bytes,
        Keep::Half => len / 2,
        Keep::Whole => len,
    };
    let (_, segment) = wal(disk).pop().expect("the log has a segment");
    let torn = &segment[segment.len() - keep..];
    let declared = u32::from_le_bytes(torn[..4].try_into().expect("a length prefix")) as usize;
    assert_eq!(declared + 24, len, "chunk {chunk} is the one torn");
    let kind = match chunk {
        0 => 3,
        6 => 5,
        _ => 4,
    };
    assert!(
        keep <= 20 || torn[20] == kind,
        "chunk {chunk} is the one torn"
    );
}

fn torn(at: At) {
    let truncated = cut(at).truncated;
    assert!(truncated > 0, "{at:?}: recovery cut the torn tail");
}

#[test]
fn a_cut_inside_the_begin_header_recovers_the_prior_tip() {
    torn(At::Chunk {
        chunk: 0,
        keep: Keep::Bytes(12),
    });
}

#[test]
fn a_cut_after_a_whole_begin_recovers_the_prior_tip() {
    torn(At::Chunk {
        chunk: 0,
        keep: Keep::Whole,
    });
}

#[test]
fn a_cut_halfway_through_any_cont_recovers_the_prior_tip() {
    for chunk in 1..=5 {
        torn(At::Chunk {
            chunk,
            keep: Keep::Half,
        });
    }
}

#[test]
fn a_cut_after_the_last_whole_cont_before_end_recovers_the_prior_tip() {
    torn(At::Chunk {
        chunk: 5,
        keep: Keep::Whole,
    });
}

#[test]
fn a_cut_halfway_through_end_recovers_the_prior_tip() {
    torn(At::Chunk {
        chunk: 6,
        keep: Keep::Half,
    });
}

#[test]
fn a_cut_before_the_sync_after_end_recovers_the_prior_tip() {
    cut(At::SyncAfterEnd);
}

#[test]
fn a_cut_after_the_blob_flush_before_the_log_tears_nothing_and_leaks_nothing() {
    let Cut {
        disk,
        seed,
        truncated,
        home,
    } = cut(At::BeforeLog);
    assert_eq!(truncated, 0, "nothing of the log was written");
    let twin = RamDisk::new();
    let twin_seed = seed_twin(&twin);
    assert_eq!(twin_seed, seed.solids.len());
    let sweep = || {
        let report =
            worth_query_ops::OpsHome::new(&home).reclaim_within_budget(ReclaimLimits::UNBOUNDED);
        report.expect("the sweep")
    };
    // Youth is the flushing process's: it died with the power, and no
    // commit the reopened home recovered names the shell, so the first
    // sweep takes all of it and the next checkpoint finds nothing more.
    let swept = sweep();
    assert_eq!(swept.objects_removed, 1, "{swept:?}");
    assert!(swept.bytes_removed >= SHELL as u64, "{swept:?}");
    assert_eq!(sweep().objects_removed, 0);
    worth_query_ops::OpsHome::new(&home)
        .checkpoint()
        .expect("a checkpoint");
    assert_eq!(sweep().objects_removed, 0, "nothing was left to age");
    let session = home.session(seed.who).expect("a session");
    for (id, row) in &seed.solids {
        assert_eq!(
            &session.pin().expect("a pin").row(*id).expect("the row"),
            row
        );
    }
    drop(session);
    home.close().expect("a close");
    drop(home);
    let (cut, kept) = (inventory(&disk), inventory(&twin));
    assert_eq!(
        (cut.blobs, cut.chunks, cut.chunk_bytes),
        (kept.blobs, kept.chunks, kept.chunk_bytes),
        "nothing of the orphan is left: {cut:?} against {kept:?}"
    );
}

/// The seed state alone, swept as the cut disk is: what reclamation must
/// leave of blobs. Returns how many solids it holds.
fn seed_twin(disk: &RamDisk) -> usize {
    let seed = seed(disk);
    let home = open(RamMedia::new(disk));
    worth_query_ops::OpsHome::new(&home)
        .checkpoint()
        .expect("a checkpoint");
    worth_query_ops::OpsHome::new(&home)
        .reclaim_within_budget(ReclaimLimits::UNBOUNDED)
        .expect("the sweep");
    home.close().expect("a close");
    seed.solids.len()
}

/// The guard that makes the immediate sweep safe: a shell committed since
/// the last checkpoint, only in the log when the power fails, is read by
/// the recovered home, and no sweep then collects it.
#[test]
fn a_shell_committed_since_the_checkpoint_survives_a_sweep_right_after_power_loss() {
    let disk = RamDisk::new();
    let seed = seed(&disk);
    let home = open(RamMedia::new(&disk));
    let session = home.session(seed.who).expect("a session");
    let row = solid("late", SHELL, 3);
    let (id, _) = session
        .act_ephemeral(world::InsertSolids {
            name: worth_query_decl::BoundedString::new("late").expect("fits"),
            len: SHELL as u32,
            count: 1,
            first_seed: 3,
        })
        .expect("the edit")
        .pop()
        .expect("one solid");
    drop(session);
    drop(home);
    disk.crash();
    let home = open(RamMedia::new(&disk));
    let swept =
        worth_query_ops::OpsHome::new(&home).reclaim_within_budget(ReclaimLimits::UNBOUNDED);
    assert_eq!(
        swept.expect("the sweep").objects_removed,
        0,
        "the log still names it"
    );
    worth_query_ops::OpsHome::new(&home)
        .checkpoint()
        .expect("a checkpoint");
    let swept =
        worth_query_ops::OpsHome::new(&home).reclaim_within_budget(ReclaimLimits::UNBOUNDED);
    assert_eq!(
        swept.expect("the sweep").objects_removed,
        0,
        "the checkpoint names it"
    );
    let session = home.session(seed.who).expect("a session");
    assert_eq!(session.pin().expect("a pin").row(id).expect("the row"), row);
}

/// Sixteen seeds of ten steps, one seed in four meeting a chunked commit
/// of 17 to 20 MiB, five frames long; [`cost`] sweeps wider.
pub const MATRIX: Matrix = Matrix::new("chunked_home_dst", 16, 10);

fn chunked_seeds(seed: u64) -> usize {
    usize::from(seed.is_multiple_of(4))
}

#[test]
fn chunked_home_dst() {
    sweep_seeds(&MATRIX, chunked_seeds, 17 * MIB);
}
