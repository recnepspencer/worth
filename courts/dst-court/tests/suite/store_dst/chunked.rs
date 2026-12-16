//! Records past one WAL frame inside the store simulation: real multi-frame
//! chunked commits at every durability tier, and chunked commits cut by a
//! crash before, after or in the middle of one of their own media
//! operations. The oracle is the simulation's: every acknowledged record
//! recovers byte-for-byte, every unacknowledged one recovers whole or not
//! at all, never as a prefix of its chunks.

use std::sync::atomic::{AtomicU64, Ordering};

use dst_court::{Matrix, Rng, Trace};
use worth_store::{
    Commit, Durability, Error, FaultEffect, FaultPlan, MediaOp, RamDisk, StoreConfig,
};

use super::model::Model;
use super::opening::{open, open_under, reopen};
use super::{run_matrix, simulate_with, Process};

/// One WAL frame's payload ceiling: every record here is longer.
pub const FRAME_LIMIT: usize = 16 << 20;
/// The slice each chunk frame carries.
const SLICE: usize = 4 << 20;

/// How often a step is a chunked commit beyond the one every seed meets,
/// how far past one frame its records reach (half small, half medium),
/// and where the rotation of plain commit and cuts starts.
#[derive(Clone, Copy, Debug)]
pub struct Mix {
    pub one_in: u64,
    pub small: (u64, u64),
    pub medium: (u64, u64),
    pub first: usize,
}

/// The default matrix: sixteen short seeds, records up to 6 MiB past one
/// frame. Each seed meets about one chunked step (a SHA-256 over 16 to
/// 22 MiB and a CRC per frame, at commit and again at reopen), so the run
/// stays under ten seconds.
pub const MATRIX: Matrix = Matrix::new("store_dst_chunked", 16, 8);
const FAST: Mix = Mix {
    one_in: 32,
    small: (1, 64 << 10),
    medium: (2 << 20, 6 << 20),
    first: 0,
};

/// Chunked commits a crash cut short, by the effect that cut them.
static CUT: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
/// Chunked commits that landed, through a crash plan or without one.
static LANDED: AtomicU64 = AtomicU64::new(0);

/// Every seed's first chunked step is the plain commit or one of the three
/// cuts, chosen by the seed, so a replayed seed meets the same one.
#[test]
fn store_dst_chunked() {
    run_matrix(&MATRIX, |seed, steps, trace| {
        let mix = Mix {
            first: (seed % 4) as usize,
            ..FAST
        };
        simulate_with(seed, steps, trace, Some(mix))
    });
    // Replaying one seed proves that seed; the matrix must cover every cut.
    if std::env::var_os("WORTH_DST_SEED").is_none() {
        let cut = CUT.each_ref().map(|count| count.load(Ordering::Relaxed));
        assert!(
            cut.iter().all(|&n| n > 0),
            "before/after/torn cuts: {cut:?}"
        );
        assert!(
            LANDED.load(Ordering::Relaxed) > 0,
            "no chunked commit landed"
        );
    }
}

/// What a chunked step works on besides the running process.
pub struct World<'a> {
    pub disk: &'a RamDisk,
    pub config: &'a StoreConfig,
    pub model: &'a mut Model,
    pub rng: &'a mut Rng,
    pub trace: &'a mut Trace,
}

/// A cheap, seed-dependent payload: a misplaced or lost slice changes it.
pub fn payload(len: usize, seed: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + 8);
    let mut word = seed | 1;
    while out.len() < len {
        word ^= word << 13;
        word ^= word >> 7;
        word ^= word << 17;
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.truncate(len);
    out
}

/// One chunked commit: plain, or with the next process armed to crash at
/// one of the commit's own appends or WAL syncs. `turn` is this step's place
/// in the run's rotation through the plain commit and the three cuts.
pub fn step(process: Process, world: World<'_>, mix: Mix, (step, turn): (usize, usize)) -> Process {
    let extra = if world.rng.chance(1, 2) {
        world.rng.range(mix.small.0, mix.small.1)
    } else {
        world.rng.range(mix.medium.0, mix.medium.1)
    };
    let len = FRAME_LIMIT + extra as usize;
    let bytes = payload(len, world.rng.next_u64());
    let frames = len.div_ceil(SLICE) as u64;
    let fault = match turn % 4 {
        0 => None,
        1 => Some(FaultEffect::CrashBefore),
        2 => Some(FaultEffect::CrashAfter),
        _ => Some(FaultEffect::TornWrite {
            keep: world.rng.index(SLICE + 64),
        }),
    };
    match fault {
        None => plain(process, world, bytes, step),
        Some(effect) => armed(process, world, bytes, (effect, frames), step),
    }
}

fn plain(mut process: Process, world: World<'_>, bytes: Vec<u8>, step: usize) -> Process {
    let durability = *world
        .rng
        .pick(&[
            Durability::StrictFullSync,
            Durability::BarrierSync,
            Durability::CheckpointSync,
            Durability::MemoryOnly,
        ])
        .expect("a pick from a non-empty pool");
    let lsn = process.store.last_lsn().get() + 1;
    let key = (world.model.epoch, lsn);
    world.trace.op(
        step,
        format_args!(
            "chunked commit lsn={lsn} {durability:?} len={}",
            bytes.len()
        ),
    );
    let outcome = process.store.commit(&bytes, durability, ());
    world.model.issued.insert(key, bytes);
    match outcome {
        Ok(Commit::Durable(done)) => {
            assert_eq!(done.lsn().get(), lsn, "commits take consecutive lsns");
            world.model.durable.insert(key);
            LANDED.fetch_add(1, Ordering::Relaxed);
            process
        }
        Ok(Commit::Pending(pending)) => {
            process.pending.push(pending);
            LANDED.fetch_add(1, Ordering::Relaxed);
            process
        }
        Err(Error::Crashed) => {
            world
                .trace
                .note("the media crashed under the chunked commit");
            world.disk.crash();
            let World {
                disk,
                config,
                model,
                rng,
                trace,
            } = world;
            open(disk, config, model, rng, trace, Some(process))
        }
        Err(error) => panic!("chunked commit: unexpected refusal {error:?}"),
    }
}

/// Power loss, a clean open to count what opening costs, power loss again,
/// and an open armed to crash at the `k`th append or WAL sync after that:
/// inside the strict chunked commit that follows.
fn armed(
    process: Process,
    world: World<'_>,
    bytes: Vec<u8>,
    (effect, frames): (FaultEffect, u64),
    step: usize,
) -> Process {
    let World {
        disk,
        config,
        model,
        rng,
        trace,
    } = world;
    let torn = matches!(effect, FaultEffect::TornWrite { .. });
    let op = if torn || rng.chance(3, 4) {
        MediaOp::Append
    } else {
        MediaOp::Sync
    };
    // Inside the commit: one of its appends, one per frame, or its sync.
    let k = match op {
        MediaOp::Sync => 1,
        _ => 1 + rng.below(frames),
    };
    trace.op(
        step,
        format_args!("power loss; arm {effect:?} at {op:?} #{k} of a chunked commit"),
    );
    disk.crash();
    let Process { store, staging, .. } = process;
    drop(store);
    let mut staging = staging;
    let Some(clean) = open_under(disk, config, FaultPlan::none(), model, &mut staging, trace)
    else {
        panic!("an open without faults crashed");
    };
    let opening = clean.media_counters();
    drop(clean);
    disk.crash();
    let before = match op {
        MediaOp::Sync => opening.file_syncs(),
        _ => opening.writes,
    };
    let plan = FaultPlan::crash_at(op, before + k, effect);
    let Some(store) = open_under(disk, config, plan, model, &mut staging, trace) else {
        // This open took another path than the clean one and the plan fired
        // inside recovery, which is itself a crash the model must survive.
        return reopen(disk, config, model, rng, trace, staging);
    };
    let lsn = store.last_lsn().get() + 1;
    let key = (model.epoch, lsn);
    trace.note(format_args!(
        "strict chunked commit lsn={lsn} len={}",
        bytes.len()
    ));
    let outcome = store.commit(&bytes, Durability::StrictFullSync, ());
    model.issued.insert(key, bytes);
    let process = Process::new(store, staging);
    match outcome {
        Ok(Commit::Durable(done)) => {
            assert_eq!(done.lsn().get(), lsn, "commits take consecutive lsns");
            model.durable.insert(key);
            LANDED.fetch_add(1, Ordering::Relaxed);
            process
        }
        Ok(Commit::Pending(_)) => panic!("a strict commit returned pending"),
        Err(Error::Crashed) => {
            let slot = match effect {
                FaultEffect::CrashBefore => 0,
                FaultEffect::CrashAfter => 1,
                _ => 2,
            };
            CUT[slot].fetch_add(1, Ordering::Relaxed);
            trace.note("the armed crash cut the chunked commit");
            disk.crash();
            open(disk, config, model, rng, trace, Some(process))
        }
        Err(error) => panic!("chunked commit: unexpected refusal {error:?}"),
    }
}
