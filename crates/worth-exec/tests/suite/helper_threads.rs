//! Reported helpers inherit the scope active at their fork.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Barrier;
use std::thread;

use worth_exec::{issue_root_work, unbounded_budget, uncancellable_token};
use worth_exec::{Error, ExecutionRequestPolicy, HelperThreads, Work};

fn reporting(threads: &HelperThreads) -> Work {
    let four = ExecutionRequestPolicy::Automatic(4.try_into().unwrap());
    issue_root_work(four, unbounded_budget(), uncancellable_token()).reporting(threads)
}

#[test]
fn every_piece_marks_only_its_innermost_scope() {
    let threads = HelperThreads::default();
    let gate = Barrier::new(4);
    let (_, outer) = threads.scoped(|| {
        let (marks, inner) = threads.scoped(|| {
            reporting(&threads)
                .map_ordered(&[(); 4], |_, _| {
                    gate.wait();
                    Ok::<_, Error>(threads.mark_scope())
                })
                .unwrap()
        });
        assert_eq!(marks, [true; 4]);
        assert!(inner);
    });
    assert!(!outer);
    assert!(!threads.mark_scope());
}

#[test]
fn a_helpers_own_helper_marks_the_original_scope() {
    let threads = HelperThreads::default();
    let root = thread::current().id();
    let gate = Barrier::new(4);
    let (marks, marked) = threads.scoped(|| {
        reporting(&threads)
            .map_ordered(&[(); 2], |_, _| {
                let parent = thread::current().id();
                reporting(&threads).map_ordered(&[(); 2], |_, _| {
                    gate.wait();
                    // Only the second-generation helper can set the mark.
                    Ok::<_, Error>(
                        parent != root && thread::current().id() != parent && threads.mark_scope(),
                    )
                })
            })
            .unwrap()
    });
    assert_eq!(marks.into_iter().flatten().filter(|m| *m).count(), 1);
    assert!(marked);
}

#[test]
fn a_panicking_helpers_mark_survives_the_callers_retry() {
    let threads = HelperThreads::default();
    let here = thread::current().id();
    let gate = Barrier::new(2);
    let started = AtomicUsize::new(0);
    let (_, marked) = threads.scoped(|| {
        reporting(&threads)
            // Either thread may claim item zero. Replay both attempts on the caller.
            .map_ordered_checked(
                &[(); 2],
                |_, _| {
                    if started.fetch_add(1, Ordering::SeqCst) < 2 {
                        gate.wait();
                    }
                    if thread::current().id() != here {
                        threads.mark_scope();
                        std::panic::resume_unwind(Box::new("a piece ends badly"));
                    }
                    Ok::<_, Error>(())
                },
                |_| false,
            )
            .expect("the caller replayed both pieces");
    });
    assert_eq!(started.into_inner(), 4);
    assert!(marked);
    assert!(!threads.mark_scope());
}
