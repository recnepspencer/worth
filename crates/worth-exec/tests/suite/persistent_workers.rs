use std::sync::Barrier;
use std::thread::{self, ThreadId};

use worth_exec::{issue_root_work, unbounded_budget, uncancellable_token};
use worth_exec::{Error, ExecPool, ExecutionRequestPolicy};

fn assert_reuse(batch: impl Fn() -> Vec<ThreadId>) {
    let warm = batch();
    assert_eq!(warm.len(), 4);
    for (i, id) in warm.iter().enumerate() {
        assert!(!warm[..i].contains(id));
    }
    for _ in 0..50 {
        let ids = batch();
        assert_eq!(ids.len(), warm.len());
        assert!(
            warm.iter().all(|id| ids.contains(id)),
            "{ids:?} vs {warm:?}"
        );
    }
}

#[test]
fn ordered_batches_reuse_all_workers() {
    let work = issue_root_work(
        ExecutionRequestPolicy::Automatic(4.try_into().unwrap()),
        unbounded_budget(),
        uncancellable_token(),
    );
    let gate = Barrier::new(4);
    assert_reuse(|| {
        work.map_ordered(&[(); 4], |_, _| {
            gate.wait();
            Ok::<_, Error>(thread::current().id())
        })
        .unwrap()
    });
}

fn worker_ids(pool: &ExecPool) -> Vec<ThreadId> {
    let gate = Barrier::new(4);
    pool.par_map(4, |_| {
        gate.wait();
        thread::current().id()
    })
}

#[test]
fn shared_batches_reuse_all_workers() {
    let pool = ExecPool::new(4.try_into().unwrap());
    assert_reuse(|| worker_ids(&pool));
}

#[test]
fn saturated_nested_maps_keep_serial_byte_order() {
    let expected: Vec<u8> = (0..16 * 13).collect();
    for width in [1, 2, 4, 8] {
        let pool = ExecPool::new(width.try_into().unwrap());
        let gate = Barrier::new(width);
        let rows = pool.par_map(16, |row| {
            let worker = thread::current().id();
            gate.wait();
            pool.par_map(13, |col| {
                assert_eq!(worker, thread::current().id());
                (row * 13 + col) as u8
            })
        });
        assert_eq!(rows.concat(), expected);
    }
}

#[test]
fn a_panic_reaches_the_caller_and_the_same_team_runs_the_next_batch() {
    let pool = ExecPool::new(4.try_into().unwrap());
    let before = worker_ids(&pool);
    let failure = std::panic::catch_unwind(|| {
        pool.par_for_each(9, |i| {
            if i == 5 {
                std::panic::resume_unwind(Box::new(37_u32));
            }
        });
    });
    assert_eq!(failure.unwrap_err().downcast_ref::<u32>(), Some(&37));
    let after = worker_ids(&pool);
    assert!(before.iter().all(|id| after.contains(id)));
}

#[test]
fn each_index_is_visited_once_including_short_and_uneven_batches() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let pool = ExecPool::new(4.try_into().unwrap());
    for len in [0, 1, 3, 17] {
        let hits: [AtomicUsize; 18] = std::array::from_fn(|_| AtomicUsize::new(0));
        pool.par_for_each(len, |i| {
            hits[i].fetch_add(1, Ordering::Relaxed);
        });
        for (i, count) in hits.into_iter().enumerate() {
            assert_eq!(count.into_inner(), usize::from(i < len));
        }
    }
}
