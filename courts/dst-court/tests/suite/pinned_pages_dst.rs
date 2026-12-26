//! Long readers against checkpoints that retire pages and reuse their
//! slots. One store keeps a tree that every write path-copies, and one home
//! keeps branches of rows. Readers stay on old versions of both while
//! writes, checkpoints, undos, branch deletions and other readers' exits
//! free the pages around them, on media that crashes at seeded operations
//! and a cache too small to hold the pages in memory.
//!
//! After every step each reader reads its whole snapshot and must find the
//! bytes it opened on. In a race step readers walk their snapshots while
//! another thread writes and checkpoints. A reference kept past its pin
//! reads its own page or is refused, never the page that took its slot. A
//! seed fixes everything but how the threads of a race step interleave.

mod tree;
mod views;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use dst_court::{Matrix, Rng, Trace};
use worth_id::HomeId;
use worth_store::{
    Error, FaultEffect, FaultPlan, MediaOp, PageRef, RamDisk, RamMedia, RootPin,
    StorageBudgetEnvelope, Store, StoreConfig,
};

use super::coverage::Coverage;
use super::matrix_run::run_matrix;
use tree::{Snapshot, Tree};

pub const MATRIX: Matrix = Matrix::new("pinned_pages_dst", 40, 160);

/// Readers open at once, and references kept after their pins ended.
const READERS: usize = 8;
const HANDLES: usize = 12;

#[test]
fn pinned_pages_dst() {
    let coverage = RefCell::new(Coverage::default());
    run_matrix(&MATRIX, |seed, steps, trace| {
        let mut rng = Rng::new(seed);
        let reached = pages(&mut rng, steps, trace);
        coverage.borrow_mut().absorb(reached);
        let reached = views::simulate(&mut rng, steps, trace);
        coverage.borrow_mut().absorb(reached);
    });
    coverage.into_inner().covers(&[
        "slot reused under a reader",
        "checkpoint under readers",
        "reader left",
        "stale reference refused",
        "race",
        "crash",
        "reopened on an interrupted checkpoint",
        "reopened on the last checkpoint",
        "view left",
        "view of an earlier commit",
        "view outlived its branch",
        "view outlived its history",
        "view read from pages",
        "view race",
        "home crash",
    ]);
}

/// The step was cut short by the media crashing under it.
struct Crashed;

/// Ends a race's readers when the writer is done, or panics.
struct Finish<'a>(&'a AtomicBool);

impl Drop for Finish<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn crashed<T>(result: Result<T, Error>, what: &str) -> Result<T, Crashed> {
    match result {
        Ok(value) => Ok(value),
        Err(Error::Crashed) => Err(Crashed),
        Err(error) => panic!("{what}: unexpected refusal {error:?}"),
    }
}

/// A plan that crashes the media within `reach` operations, or at one of
/// its next manifest replacements, most times.
fn faults(rng: &mut Rng, reach: u64) -> FaultPlan {
    if rng.chance(1, 4) {
        return FaultPlan::none();
    }
    let effect = match rng.index(3) {
        0 => FaultEffect::CrashBefore,
        1 => FaultEffect::CrashAfter,
        _ => FaultEffect::TornWrite {
            keep: rng.index(90),
        },
    };
    if rng.chance(1, 3) {
        return FaultPlan::crash_at(MediaOp::AtomicReplace, 2 + rng.below(6), effect);
    }
    FaultPlan::crash_at_step(1 + rng.below(reach), effect)
}

/// A pinned version and everything it read when it was opened.
struct Reader {
    pin: RootPin,
    snapshot: Snapshot,
}

/// One open store. Its readers die with it.
struct Process {
    store: Store,
    tree: Tree,
    readers: Vec<Reader>,
    /// Pages of versions whose readers left.
    handles: Vec<(PageRef, Arc<[u8]>)>,
}

impl Process {
    /// Every reader reads its snapshot, and every kept reference its own
    /// page or nothing.
    fn check(&self, coverage: &mut Coverage) -> Result<(), Crashed> {
        for reader in &self.readers {
            reader.check(&self.store)?;
        }
        if refused(&self.store, &self.handles)? > 0 {
            coverage.note("stale reference refused");
        }
        Ok(())
    }

    fn write(&mut self, rng: &mut Rng, coverage: &mut Coverage) -> Result<(), Crashed> {
        let fresh = crashed(self.tree.replace(&self.store, rng), "a tree write")?;
        let held = self
            .readers
            .iter()
            .flat_map(|reader| reader.snapshot.pages());
        let held: Vec<u64> = held.map(PageRef::slot).collect();
        for page in &fresh {
            assert!(
                !held.contains(&page.slot()),
                "{page:?} took the slot of a pinned page"
            );
        }
        if !held.is_empty() && fresh.iter().any(|page| page.generation() > 1) {
            coverage.note("slot reused under a reader");
        }
        Ok(())
    }

    /// Readers on their own threads walk their snapshots, and one tries the
    /// kept references, until the writer has checkpointed a few versions.
    fn race(&mut self, rng: &mut Rng, published: &mut Published) -> Result<(), Crashed> {
        let done = AtomicBool::new(false);
        let (store, readers, tree) = (&self.store, &self.readers, &mut self.tree);
        let handles = &self.handles;
        std::thread::scope(|scope| {
            let walk = |read: &dyn Fn() -> Result<(), Crashed>| {
                while !done.load(Ordering::Acquire) {
                    read()?;
                }
                read()
            };
            let mut walkers =
                vec![scope.spawn(move || walk(&|| refused(store, handles).map(drop)))];
            for reader in readers {
                walkers.push(scope.spawn(move || walk(&|| reader.check(store))));
            }
            let finish = Finish(&done);
            let written = (0..rng.range(1, 4)).try_for_each(|_| {
                for _ in 0..rng.range(1, 3) {
                    tree.replace(store, rng)?;
                }
                let reclaim = rng.chance(1, 2);
                published.checkpoint(store, tree, reclaim)
            });
            drop(finish);
            for walker in walkers {
                walker.join().expect("a racing reader finishes")?;
            }
            crashed(written, "a racing writer")
        })
    }
}

/// How many of the kept references are refused. The others read their page.
fn refused(store: &Store, handles: &[(PageRef, Arc<[u8]>)]) -> Result<usize, Crashed> {
    let mut refused = 0;
    for (page, bytes) in handles {
        match store.pages().read(*page) {
            Ok(read) => assert!(read == *bytes, "{page:?} reads another page"),
            Err(Error::StaleGeneration { .. } | Error::PageMissing { .. }) => refused += 1,
            Err(Error::Crashed) => return Err(Crashed),
            Err(error) => panic!("a kept reference to {page:?}: {error:?}"),
        }
    }
    Ok(refused)
}

impl Reader {
    fn check(&self, store: &Store) -> Result<(), Crashed> {
        self.snapshot.check(store, &self.pin)
    }
}

/// The versions a cold open may find: the last checkpoint taken, then any a
/// crash cut short. A fresh store holds none.
struct Published(Vec<Option<Snapshot>>);

impl Published {
    fn checkpoint(&mut self, store: &Store, tree: &Tree, reclaim: bool) -> Result<(), Error> {
        let version = tree.snapshot();
        let root = version.root();
        self.0.push(Some(version));
        if reclaim {
            store.reclaim_pages(&[root], store.last_lsn())?;
        } else {
            store.checkpoint(&[root], store.last_lsn())?;
        }
        self.0.drain(..self.0.len() - 1);
        Ok(())
    }
}

/// Drives one store for `steps` steps.
fn pages(rng: &mut Rng, steps: usize, trace: &mut Trace) -> Coverage {
    let disk = RamDisk::new();
    let envelope =
        StorageBudgetEnvelope::new(64 << 10, 0, 32 << 10, 16 << 10).expect("a valid envelope");
    let config = StoreConfig::new(HomeId::from_bytes([0xD8; 16])).with_envelope(envelope);
    let mut coverage = Coverage::default();
    let mut published = Published(vec![None]);
    let mut process = None;
    for step in 0..steps {
        let mut open = match process.take() {
            Some(open) => open,
            None => {
                trace.op(step, "open the store");
                let Some(opened) = reopen(&disk, &config, &mut published, rng, &mut coverage)
                else {
                    disk.crash();
                    continue;
                };
                opened
            }
        };
        let stepped = act(&mut open, &mut published, rng, &mut coverage, (step, trace));
        if stepped.and_then(|()| open.check(&mut coverage)).is_ok() {
            process = Some(open);
        } else {
            trace.note("the media crashed");
            coverage.note("crash");
            drop(open);
            disk.crash();
        }
    }
    coverage
}

/// Opens the store and checks it holds the last checkpoint, or the one the
/// crash interrupted. Answers nothing if the media crashes again.
fn reopen(
    disk: &RamDisk,
    config: &StoreConfig,
    published: &mut Published,
    rng: &mut Rng,
    coverage: &mut Coverage,
) -> Option<Process> {
    let media = RamMedia::with_faults(disk, faults(rng, 600));
    let (store, recovery) = match Store::open(media, config.clone()) {
        Ok(opened) => opened,
        Err(Error::Crashed) => return None,
        Err(error) => panic!("recovery refused: {error:?}"),
    };
    let root = recovery.roots().first().copied();
    let held = std::mem::take(&mut published.0);
    let found = held
        .into_iter()
        .enumerate()
        .find(|(_, version)| version.as_ref().map(Snapshot::root) == root);
    let Some((at, version)) = found else {
        panic!("recovered {root:?}, which no checkpoint named");
    };
    published.0.push(version.clone());
    let tree = match version {
        Some(version) => {
            coverage.note(match at {
                0 => "reopened on the last checkpoint",
                _ => "reopened on an interrupted checkpoint",
            });
            Tree::opened(version)
        }
        None => crashed(Tree::grown(&store, rng), "the first version").ok()?,
    };
    Some(Process {
        store,
        tree,
        readers: Vec::new(),
        handles: Vec::new(),
    })
}

fn act(
    process: &mut Process,
    published: &mut Published,
    rng: &mut Rng,
    coverage: &mut Coverage,
    (step, trace): (usize, &mut Trace),
) -> Result<(), Crashed> {
    match rng.weighted(&[40, 22, 14, 18, 4, 2]) {
        0 => {
            trace.op(step, "write a version");
            process.write(rng, coverage)
        }
        1 => {
            let reclaim = rng.chance(1, 2);
            trace.op(
                step,
                if reclaim {
                    "reclaim pages"
                } else {
                    "checkpoint"
                },
            );
            let taken = published.checkpoint(&process.store, &process.tree, reclaim);
            crashed(taken, "a checkpoint")?;
            if !process.readers.is_empty() {
                coverage.note("checkpoint under readers");
            }
            Ok(())
        }
        2 if !process.readers.is_empty() => {
            let reader = process
                .readers
                .swap_remove(rng.index(process.readers.len()));
            trace.op(
                step,
                format_args!("reader of {:?} leaves", reader.pin.root()),
            );
            process.handles.extend(reader.snapshot.page_bytes());
            let spare = process.handles.len().saturating_sub(HANDLES);
            process.handles.drain(..spare);
            coverage.note("reader left");
            Ok(())
        }
        3 if process.readers.len() < READERS => {
            let snapshot = process.tree.snapshot();
            let root = snapshot.root();
            trace.op(step, format_args!("reader opens {root:?}"));
            let pin = crashed(process.store.pages().pin_root(root), "a root pin")?;
            process.readers.push(Reader { pin, snapshot });
            Ok(())
        }
        4 => {
            trace.op(step, "readers race a writer and its checkpoints");
            process.race(rng, published)?;
            coverage.note("race");
            Ok(())
        }
        5 => {
            trace.op(step, "power loss");
            Err(Crashed)
        }
        _ => {
            trace.op(step, "write a version");
            process.write(rng, coverage)
        }
    }
}
