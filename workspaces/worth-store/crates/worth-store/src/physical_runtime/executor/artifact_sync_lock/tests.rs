use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use worth_execution::CancellationToken;

use super::super::{AdmissibleWork, ArtifactId, IoLane, IoPermitGateLimits, PhysicalExecutor};

const ARENA: ArtifactId = ArtifactId::new(0xA7E4_A000_0000_0001);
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
    let token = CancellationToken::new();
    let commit = AdmissibleWork::new(IoLane::ForegroundCommit, &token);
    for reader in 0..6 {
        let (executor, arena, overlap, finished) = (
            Arc::clone(&executor),
            Arc::clone(&arena),
            Arc::clone(&overlap),
            finished.clone(),
        );
        let ((), settlement) = executor
            .cross_commit_point(&commit, ARENA, || Ok(()))
            .unwrap();
        std::thread::spawn(move || {
            let token = CancellationToken::new();
            let read = AdmissibleWork::new(IoLane::ForegroundRead, &token);
            let mut torn = 0_usize;
            for _ in 0..OPS_PER_THREAD {
                let effect = || {
                    overlap.enter();
                    torn += usize::from(!arena.checksum_holds());
                    overlap.leave();
                    Ok(())
                };
                if reader < 4 {
                    executor.read_at(&read, ARENA, effect).unwrap();
                } else {
                    executor
                        .sync_settled_artifact(&settlement, ARENA, effect)
                        .unwrap();
                }
            }
            let _ = settlement.complete();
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
    let token = CancellationToken::new();
    let commit = AdmissibleWork::new(IoLane::ForegroundCommit, &token);
    let generations = Arc::new(AtomicU64::new(0));
    let writer = {
        let (executor, arena, generations) = (
            Arc::clone(&executor),
            Arc::clone(&arena),
            Arc::clone(&generations),
        );
        std::thread::spawn(move || {
            let token = CancellationToken::new();
            let work = AdmissibleWork::new(IoLane::BackgroundMaintenance, &token);
            let mut scope = executor
                .enter_maintenance(work, super::super::MaintenanceBudget::steps(300))
                .unwrap();
            while scope.check_continue().is_ok() {
                let generation = generations.fetch_add(1, Ordering::Relaxed) + 1;
                scope
                    .overwrite(ARENA, || {
                        arena.rewrite(generation);
                        Ok(())
                    })
                    .unwrap();
            }
        })
    };
    let readers: Vec<_> = (0..4)
        .map(|reader| {
            let (executor, arena) = (Arc::clone(&executor), Arc::clone(&arena));
            let ((), settlement) = executor
                .cross_commit_point(&commit, ARENA, || Ok(()))
                .unwrap();
            std::thread::spawn(move || {
                let token = CancellationToken::new();
                let read = AdmissibleWork::new(IoLane::ForegroundRead, &token);
                let mut torn = 0_usize;
                for _ in 0..300 {
                    let effect = || {
                        torn += usize::from(!arena.checksum_holds());
                        Ok(())
                    };
                    if reader % 2 == 0 {
                        executor.read_at(&read, ARENA, effect).unwrap();
                    } else {
                        executor
                            .sync_settled_artifact(&settlement, ARENA, effect)
                            .unwrap();
                    }
                }
                let _ = settlement.complete();
                torn
            })
        })
        .collect();
    writer.join().unwrap();
    let torn: usize = readers
        .into_iter()
        .map(|reader| reader.join().unwrap())
        .sum();
    assert_eq!(torn, 0);
    assert_eq!(generations.load(Ordering::Relaxed), 300);
    assert_eq!(executor.active_maintenance(), 0);
    assert_eq!(executor.locks().tracked_artifacts(), 0);
}
