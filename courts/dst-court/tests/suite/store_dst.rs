//! `worth-store` under crashes, torn writes, power loss and bit rot: random
//! commits at every durability tier, page writes and links, root and frame
//! pins, checkpoints that retire unreachable pages, blob staging and
//! collection — all on a `RamDisk` whose media handle crashes at a seeded
//! operation, under a tight `StorageBudgetEnvelope`. Every cold open must
//! reproduce each acknowledged record and checkpointed page byte-for-byte;
//! reclamation must never reuse a reachable, pinned or staged slot; the
//! cache must stay inside its envelope; damaged pages must fail closed.

mod blobs;
mod checkpoints;
mod model;
mod replica_election;

use dst_court::{Matrix, Rng, Trace};
use worth_id::HomeId;
use worth_store::{
    Commit, Durability, Error, FaultEffect, FaultPlan, PageRef, PendingCommit, PinnedFrame,
    RamDisk, RamMedia, RootPin, StorageBudgetEnvelope, Store, StoreConfig,
};

use super::matrix_run::run_matrix;
use model::{Model, PageModel};

pub const MATRIX: Matrix = Matrix::new("store_dst", 28, 200);

/// What the running process holds; all of it dies with a crash.
struct Process {
    store: Store,
    pending: Vec<PendingCommit<()>>,
    roots: Vec<RootPin>,
    frames: Vec<PinnedFrame>,
    staging: blobs::Staging,
}

/// The step was cut short by the media crashing under it.
struct Crashed;

fn crashed<T>(result: Result<T, Error>, what: &str) -> Result<T, Crashed> {
    match result {
        Ok(value) => Ok(value),
        Err(Error::Crashed) => Err(Crashed),
        Err(error) => panic!("{what}: unexpected refusal {error:?}"),
    }
}

#[test]
fn store_dst() {
    run_matrix(&MATRIX, simulate);
}

fn config(rng: &mut Rng) -> (StoreConfig, StorageBudgetEnvelope) {
    let cache = (64 << 10) * rng.range(1, 3);
    let envelope = StorageBudgetEnvelope::new(cache, 16 << 10, 16 << 10, rng.range(1, 8) << 10)
        .expect("valid envelope");
    let config = StoreConfig::new(HomeId::from_bytes([0xD5; 16]))
        .with_envelope(envelope)
        .with_segment_bytes(4096 * rng.range(1, 4));
    (config, envelope)
}

fn simulate(seed: u64, steps: usize, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    let disk = RamDisk::new();
    let (config, envelope) = config(&mut rng);
    let mut model = Model::default();
    let mut process = open(&disk, &config, &mut model, &mut rng, trace, None);
    for step in 0..steps {
        let outcome = act(&mut process, &mut model, &mut rng, &disk, step, trace);
        let outcome = outcome.and_then(|()| check(&process, &model, envelope));
        if outcome.is_err() {
            trace.note("the media crashed under the step: power loss, then a cold open");
            disk.crash();
            process = open(&disk, &config, &mut model, &mut rng, trace, Some(process));
        }
    }
    // A last clean cold open must still reproduce everything acknowledged.
    trace.op(steps, "final power loss and clean cold open");
    disk.crash();
    drop(process);
    let (store, recovery) =
        Store::open(RamMedia::new(&disk), config).expect("a clean open recovers");
    let checked = model
        .recover(&store, &recovery)
        .and_then(|()| model.check_blobs(&store));
    crashed(checked, "final checks").unwrap_or_else(|_| panic!("a clean media crashed"));
}

/// Opens a process on the disk, retrying through crashes injected into
/// recovery itself, and checks the recovered state against the model.
fn open(
    disk: &RamDisk,
    config: &StoreConfig,
    model: &mut Model,
    rng: &mut Rng,
    trace: &mut Trace,
    old: Option<Process>,
) -> Process {
    let mut staging = old.map(|p| p.staging).unwrap_or_default();
    loop {
        let plan = if rng.chance(3, 4) {
            let effect = match rng.index(3) {
                0 => FaultEffect::CrashBefore,
                1 => FaultEffect::CrashAfter,
                _ => FaultEffect::TornWrite {
                    keep: rng.index(80),
                },
            };
            // Some crashes land inside recovery itself, most later.
            let reach = if rng.chance(1, 4) { 12 } else { 250 };
            FaultPlan::crash_at_step(1 + rng.below(reach), effect)
        } else {
            FaultPlan::none()
        };
        trace.note(format_args!("open with {plan:?}"));
        let (store, recovery) = match Store::open(RamMedia::with_faults(disk, plan), config.clone())
        {
            Ok(opened) => opened,
            Err(Error::Crashed) => {
                trace.note("crashed during recovery");
                disk.crash();
                continue;
            }
            Err(error) => panic!("recovery refused: {error:?}"),
        };
        let checked = model
            .recover(&store, &recovery)
            .and_then(|()| model.check_blobs(&store));
        blobs::reopened(&mut staging, &store);
        if crashed(checked, "checks after open").is_err() {
            disk.crash();
            continue;
        }
        return Process {
            store,
            pending: Vec::new(),
            roots: Vec::new(),
            frames: Vec::new(),
            staging,
        };
    }
}

fn act(
    process: &mut Process,
    model: &mut Model,
    rng: &mut Rng,
    disk: &RamDisk,
    step: usize,
    trace: &mut Trace,
) -> Result<(), Crashed> {
    let store = &process.store;
    match rng.weighted(&[22, 5, 16, 5, 4, 4, 3, 9, 3, 1, 10]) {
        0 => {
            let durability = *rng
                .pick(&[
                    Durability::StrictFullSync,
                    Durability::BarrierSync,
                    Durability::CheckpointSync,
                    Durability::MemoryOnly,
                ])
                .expect("a pick from a non-empty pool");
            let len = rng.range(1, 900) as usize;
            let payload = rng.bytes(len);
            let lsn = store.last_lsn().get() + 1;
            trace.op(
                step,
                format_args!("commit lsn={lsn} {durability:?} len={}", payload.len()),
            );
            model.issued.insert((model.epoch, lsn), payload.clone());
            match crashed(store.commit(&payload, durability, ()), "commit")? {
                Commit::Durable(done) => {
                    assert_eq!(done.lsn().get(), lsn, "commits take consecutive lsns");
                    model.durable.insert((model.epoch, lsn));
                }
                Commit::Pending(pending) => process.pending.push(pending),
            }
        }
        1 if !process.pending.is_empty() => {
            let pending = process.pending.remove(rng.index(process.pending.len()));
            trace.op(
                step,
                format_args!("make_durable lsn={}", pending.lsn().get()),
            );
            let done = crashed(store.make_durable(pending), "make_durable")?;
            model.durable.insert((model.epoch, done.lsn().get()));
        }
        2 => write_page(process, model, rng, step, trace)?,
        3 if !model.live.is_empty() => {
            let root = pick_page(model, rng);
            trace.op(step, format_args!("pin_root {root:?}"));
            process
                .roots
                .push(crashed(store.pages().pin_root(root), "pin_root")?);
        }
        4 if !process.roots.is_empty() => {
            let pin = process.roots.swap_remove(rng.index(process.roots.len()));
            trace.op(step, format_args!("unpin root {:?}", pin.root()));
            let page = pin.root();
            if !model.damaged.contains(&page) {
                let bytes = crashed(pin.read(page), "read under a root pin")?;
                assert_eq!(
                    &bytes[..],
                    model.live[&page].bytes.as_slice(),
                    "a pinned root reads back"
                );
            }
        }
        5 if !model.live.is_empty() => {
            let page = pick_page(model, rng);
            trace.op(step, format_args!("pin_frame {page:?}"));
            match store.pages().pin_frame(page) {
                Ok(frame) => process.frames.push(frame),
                Err(Error::Crashed) => return Err(Crashed),
                Err(Error::BudgetExceeded { .. } | Error::CacheSaturated { .. }) => {
                    trace.note("refused inside the budget")
                }
                Err(Error::Corrupt { .. }) if model.damaged.contains(&page) => {
                    trace.note("damaged page refused")
                }
                Err(error) => panic!("pin_frame {page:?}: {error:?}"),
            }
        }
        6 if !process.frames.is_empty() => {
            let frame = process.frames.swap_remove(rng.index(process.frames.len()));
            trace.op(step, format_args!("unpin frame {:?}", frame.page()));
        }
        7 => checkpoints::checkpoint(process, model, rng, step, trace)?,
        8 => {
            trace.op(step, "power loss");
            return Err(Crashed);
        }
        9 => return damage(process, model, rng, disk, step, trace),
        _ => crashed(
            blobs::step(store, model, &mut process.staging, rng, step, trace),
            "blob step",
        )?,
    }
    Ok(())
}

fn pick_page(model: &Model, rng: &mut Rng) -> PageRef {
    *model
        .live
        .keys()
        .nth(rng.index(model.live.len()))
        .expect("in range")
}

fn write_page(
    process: &mut Process,
    model: &mut Model,
    rng: &mut Rng,
    step: usize,
    trace: &mut Trace,
) -> Result<(), Crashed> {
    let len = if rng.chance(1, 8) {
        rng.range(3_000, worth_store::MAX_PAGE_BYTES as u64)
    } else {
        rng.range(1, 1_500)
    } as usize;
    let bytes = rng.bytes(len);
    let mut children = Vec::new();
    for _ in 0..rng.below(4) {
        if !model.live.is_empty() {
            let child = pick_page(model, rng);
            if !children.contains(&child) {
                children.push(child);
            }
        }
    }
    trace.op(
        step,
        format_args!("write page len={len} children={children:?}"),
    );
    match process.store.pages().write(&bytes, &children) {
        Ok(page) => {
            let protected = Model::reach(&model.live, &model.published.roots)
                .into_iter()
                .chain(process.roots.iter().map(RootPin::root));
            for held in protected {
                assert_ne!(
                    held.slot(),
                    page.slot(),
                    "a fresh page reused the slot of reachable or pinned {held:?}"
                );
            }
            assert!(
                !model.live.keys().any(|live| live.slot() == page.slot()),
                "a fresh page reused a live slot"
            );
            model.live.insert(page, PageModel { bytes, children });
            Ok(())
        }
        Err(Error::Crashed) => Err(Crashed),
        Err(Error::BudgetExceeded { .. } | Error::CacheSaturated { .. }) => {
            trace.note("refused inside the budget");
            Ok(())
        }
        Err(error) => panic!("page write: {error:?}"),
    }
}

/// Power loss, then bit rot in one checkpointed page: the cold open must
/// refuse that page with a typed error and serve every other one.
fn damage(
    _process: &mut Process,
    model: &mut Model,
    rng: &mut Rng,
    disk: &RamDisk,
    step: usize,
    trace: &mut Trace,
) -> Result<(), Crashed> {
    let reachable: Vec<PageRef> = Model::reach(&model.published.table, &model.published.roots)
        .into_iter()
        .filter(|page| !model.damaged.contains(page))
        .collect();
    if reachable.is_empty() {
        return Ok(());
    }
    let page = *rng.pick(&reachable).expect("a pick from a non-empty pool");
    let len = model.published.table[&page].bytes.len();
    let offset = page.slot() as usize * 4096 + 16 + rng.index(len);
    trace.op(
        step,
        format_args!("power loss, then flip a byte of {page:?} at {offset}"),
    );
    disk.crash();
    let byte = disk.contents("pages/slots.dat").expect("slots exist")[offset];
    assert!(
        disk.corrupt("pages/slots.dat", offset, &[byte ^ 0x5A]),
        "the slot is on the media"
    );
    model.damaged.insert(page);
    Err(Crashed)
}

/// Invariants after every step: live pages read back (damaged ones fail
/// closed) and the cache stays inside its envelope.
fn check(process: &Process, model: &Model, envelope: StorageBudgetEnvelope) -> Result<(), Crashed> {
    for page in model.live.keys() {
        crashed(
            model.check_page(&process.store, *page, "a live page"),
            "page check",
        )?;
    }
    let stats = process.store.pages().cache_pool().stats();
    assert!(
        stats.resident_bytes <= envelope.cache_bytes(),
        "resident {} over {}",
        stats.resident_bytes,
        envelope.cache_bytes()
    );
    assert!(
        stats.pinned_bytes <= envelope.pinned_bytes(),
        "pinned {} over {}",
        stats.pinned_bytes,
        envelope.pinned_bytes()
    );
    assert!(
        stats.dirty_bytes <= envelope.dirty_bytes(),
        "dirty {} over {}",
        stats.dirty_bytes,
        envelope.dirty_bytes()
    );
    Ok(())
}
