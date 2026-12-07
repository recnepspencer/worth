use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Barrier};
use std::time::Duration;

use super::super::{
    AdmissibleWork, ArtifactAccess, ArtifactId, IoLane, IoPermitGateLimits, MaintenanceBudget,
    PhysicalExecutor,
};
use super::ArtifactSyncLock;

const ARENA: ArtifactId = ArtifactId::new(0xA7E4_A000_0000_0001);
const SHARED: [(ArtifactId, ArtifactAccess); 1] = [(ARENA, ArtifactAccess::Shared)];
const EXCLUSIVE: [(ArtifactId, ArtifactAccess); 1] = [(ARENA, ArtifactAccess::Exclusive)];
const WORDS: usize = 64;

fn executor() -> Arc<PhysicalExecutor> {
    Arc::new(PhysicalExecutor::new(IoPermitGateLimits::new(
        NonZeroUsize::new(8).unwrap(),
        NonZeroUsize::new(8).unwrap(),
    )))
}

/// An arena whose every word holds one generation; a torn write would leave
/// two generations visible to a reader.
struct Arena {
    words: [AtomicU64; WORDS],
}

impl Arena {
    fn checksum_holds(&self) -> bool {
        let first = self.words[0].load(Ordering::Relaxed);
        self.words
            .iter()
            .all(|word| word.load(Ordering::Relaxed) == first)
    }

    fn rewrite(&self, generation: u64) {
        for word in &self.words {
            word.store(generation, Ordering::Relaxed);
            std::hint::spin_loop();
        }
    }
}

/// Holders inside one critical section, and the most ever seen at once.
#[derive(Default)]
struct Overlap {
    inside: AtomicUsize,
    most: AtomicUsize,
}

impl Overlap {
    fn enter(&self) {
        let now = self.inside.fetch_add(1, Ordering::AcqRel) + 1;
        self.most.fetch_max(now, Ordering::AcqRel);
        for _ in 0..64 {
            std::hint::spin_loop();
        }
    }

    fn leave(&self) {
        self.inside.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Four readers and two syncers run 2,000 interleaved `pread` and `fsync`
/// operations on one arena. Both take the arena's lock shared: no caller is
/// refused, every read sees a whole generation, nothing deadlocks, and reads
/// do overlap the barriers.
#[test]
fn concurrent_reads_and_fsyncs_of_one_artifact_share_its_lock() {
    const OPS_PER_THREAD: usize = 2_000 / 6 + 1;
    let executor = executor();
    let arena = Arc::new(Arena {
        words: std::array::from_fn(|_| AtomicU64::new(7)),
    });
    let overlap = Arc::new(Overlap::default());
    let (finished, done) = mpsc::channel();
    for reader in 0..6 {
        let (executor, arena, overlap, finished) = (
            Arc::clone(&executor),
            Arc::clone(&arena),
            Arc::clone(&overlap),
            finished.clone(),
        );
        std::thread::spawn(move || {
            // Readers read; syncers run a WAL-style durability barrier.
            let lane = if reader < 4 {
                IoLane::ForegroundRead
            } else {
                IoLane::ForegroundCommit
            };
            let work = AdmissibleWork::shutdown_bound(lane);
            let mut torn = 0_usize;
            for _ in 0..OPS_PER_THREAD {
                let effect = executor.admit_effect(&work, &SHARED).unwrap();
                overlap.enter();
                torn += usize::from(!arena.checksum_holds());
                overlap.leave();
                drop(effect);
            }
            finished.send(torn).unwrap();
        });
    }
    drop(finished);
    let torn: usize = (0..6)
        .map(|_| {
            done.recv_timeout(Duration::from_secs(30))
                .expect("no reader or syncer deadlocks")
        })
        .sum();
    assert_eq!(torn, 0);
    assert!(
        overlap.most.load(Ordering::Acquire) >= 2,
        "reads and barriers never overlapped"
    );
    assert_eq!(executor.locks().tracked_artifacts(), 0);
}

/// An overwrite excludes every reader and syncer of its artifact, so no read
/// observes a half-written generation; another artifact is untouched.
#[test]
fn an_overwrite_excludes_reads_and_fsyncs_of_its_artifact() {
    let executor = executor();
    let arena = Arc::new(Arena {
        words: std::array::from_fn(|_| AtomicU64::new(0)),
    });
    let generations = Arc::new(AtomicU64::new(0));
    let writer = {
        let (executor, arena, generations) = (
            Arc::clone(&executor),
            Arc::clone(&arena),
            Arc::clone(&generations),
        );
        std::thread::spawn(move || {
            let pass = AdmissibleWork::shutdown_bound(IoLane::BackgroundMaintenance);
            executor.run_maintenance(pass, MaintenanceBudget::steps(300), |scope| {
                while scope.admit().is_ok() {
                    let generation = generations.fetch_add(1, Ordering::Relaxed) + 1;
                    let overwrite = executor.admit_effect(&pass, &EXCLUSIVE).unwrap();
                    arena.rewrite(generation);
                    drop(overwrite);
                }
            })
        })
    };
    let readers: Vec<_> = (0..4)
        .map(|reader| {
            let (executor, arena) = (Arc::clone(&executor), Arc::clone(&arena));
            std::thread::spawn(move || {
                let lane = if reader % 2 == 0 {
                    IoLane::ForegroundRead
                } else {
                    IoLane::ForegroundCommit
                };
                let work = AdmissibleWork::shutdown_bound(lane);
                let mut torn = 0_usize;
                for _ in 0..300 {
                    let effect = executor.admit_effect(&work, &SHARED).unwrap();
                    torn += usize::from(!arena.checksum_holds());
                    drop(effect);
                }
                torn
            })
        })
        .collect();
    // The 301st step spent the budget, which refuses the finished pass.
    assert!(writer.join().unwrap().is_err());
    let torn: usize = readers
        .into_iter()
        .map(|reader| reader.join().unwrap())
        .sum();
    assert_eq!(torn, 0);
    assert_eq!(generations.load(Ordering::Relaxed), 300);
    assert_eq!(executor.active_maintenance(), 0);
    assert_eq!(executor.locks().tracked_artifacts(), 0);
}

/// Shared holders of one artifact release together on many threads at once,
/// across 512 distinct artifacts. However the releases interleave, and
/// whichever thread drops a gate's last reference, every table entry is
/// retired: none is stranded behind a holder that observed the artifact still
/// busy and returned before its own reference dropped.
#[test]
fn overlapping_shared_releases_never_strand_a_table_entry() {
    const ARTIFACTS: u64 = 512;
    const HOLDERS: usize = 4;
    const ROUNDS: usize = 8;
    let executor = Arc::new(PhysicalExecutor::new(IoPermitGateLimits::new(
        NonZeroUsize::new(HOLDERS).unwrap(),
        NonZeroUsize::MIN,
    )));
    for _ in 0..ROUNDS {
        let held = Arc::new(Barrier::new(HOLDERS));
        let release = Arc::new(Barrier::new(HOLDERS));
        let holders: Vec<_> = (0..HOLDERS)
            .map(|_| {
                let (executor, held, release) = (
                    Arc::clone(&executor),
                    Arc::clone(&held),
                    Arc::clone(&release),
                );
                std::thread::spawn(move || {
                    let work = AdmissibleWork::shutdown_bound(IoLane::ForegroundRead);
                    let artifacts: Vec<_> = (0..ARTIFACTS)
                        .map(|raw| (ArtifactId::new(raw), ArtifactAccess::Shared))
                        .collect();
                    let effect = executor.admit_effect(&work, &artifacts).unwrap();
                    held.wait();
                    release.wait();
                    drop(effect);
                })
            })
            .collect();
        for holder in holders {
            holder.join().unwrap();
        }
        assert_eq!(executor.locks().tracked_artifacts(), 0);
    }
}

/// An effect naming one artifact twice locks it once, exclusively if either
/// naming is exclusive, so it never waits on itself.
#[test]
fn an_artifact_named_twice_is_locked_once_at_its_strongest_access() {
    let executor = executor();
    let work = AdmissibleWork::shutdown_bound(IoLane::ForegroundCommit);
    let both = [
        (ARENA, ArtifactAccess::Shared),
        (ARENA, ArtifactAccess::Exclusive),
    ];
    let effect = executor.admit_effect(&work, &both).unwrap();
    let locks = ArtifactSyncLock::clone(executor.locks());
    let (sent, received) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let reading = AdmissibleWork::shutdown_bound(IoLane::ForegroundRead);
        let permit = executor.gate().acquire(&reading).unwrap();
        let guards = locks.lock_all(&permit, &SHARED);
        sent.send(()).unwrap();
        drop(guards);
    });
    assert!(
        received.recv_timeout(Duration::from_millis(50)).is_err(),
        "the exclusive naming won, so a reader waits"
    );
    drop(effect);
    received
        .recv_timeout(Duration::from_secs(10))
        .expect("the reader is granted once the effect releases");
    reader.join().unwrap();
}
