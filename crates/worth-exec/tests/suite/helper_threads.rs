//! Work reporting its helpers names, for each one running a piece, the
//! thread that handed it the piece, through every nested operation, and
//! forgets it once the piece ends, a panicking one included.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Barrier, Mutex};
use std::thread::{self, ThreadId};

use worth_exec::{issue_root_work, unbounded_budget, uncancellable_token};
use worth_exec::{Error, ExecutionRequestPolicy, HelperThreads, Work};

fn reporting(threads: &HelperThreads) -> Work {
    let four = ExecutionRequestPolicy::Automatic(4.try_into().unwrap());
    issue_root_work(four, unbounded_budget(), uncancellable_token()).reporting(threads)
}

/// The thread at the start of `at`'s chain of callers.
fn origin(threads: &HelperThreads, mut at: ThreadId) -> ThreadId {
    while let Some(caller) = threads.caller_of(at) {
        at = caller;
    }
    at
}

#[test]
fn every_piece_of_a_map_leads_back_to_the_thread_that_started_it() {
    let (threads, here) = (HelperThreads::default(), thread::current().id());
    let gate = Barrier::new(4);
    let ran = reporting(&threads)
        .map_ordered(&[(); 4], |_, _| {
            gate.wait();
            let at = thread::current().id();
            assert_eq!(threads.caller_of(at), (at != here).then_some(here));
            Ok::<_, Error>(at)
        })
        .unwrap();
    for at in ran {
        assert_eq!(threads.caller_of(at), None, "its piece ended");
    }
}

#[test]
fn a_nested_map_on_a_helper_leads_back_through_it() {
    let (threads, here) = (HelperThreads::default(), thread::current().id());
    let (gate, seen) = (Barrier::new(4), Mutex::new(Vec::new()));
    let leaf = |_: &Work, _: &()| {
        gate.wait();
        let at = thread::current().id();
        assert_eq!(origin(&threads, at), here);
        seen.lock().unwrap().push(at);
        Ok::<_, Error>(())
    };
    reporting(&threads)
        .map_ordered(&[(); 2], |_, _| {
            reporting(&threads).map_ordered(&[(); 2], leaf)
        })
        .unwrap();
    let ran = seen.into_inner().unwrap();
    assert_eq!(ran.len(), 4);
    assert!(ran.iter().all(|at| threads.caller_of(*at).is_none()));
}

#[test]
fn a_helper_whose_piece_panics_is_forgotten() {
    let (threads, here) = (HelperThreads::default(), thread::current().id());
    let (gate, helper) = (Barrier::new(2), Mutex::new(None));
    let started = AtomicUsize::new(0);
    reporting(&threads)
        .map_ordered(&[(); 2], |_, _| {
            // The two pieces meet once; a retry of the lost one runs alone.
            if started.fetch_add(1, Ordering::SeqCst) < 2 {
                gate.wait();
            }
            let at = thread::current().id();
            if at != here {
                *helper.lock().unwrap() = Some(at);
                std::panic::resume_unwind(Box::new("a piece ends badly"));
            }
            Ok::<_, Error>(())
        })
        .expect("the caller ran the lost piece again");
    let helper = helper.into_inner().unwrap().expect("a helper ran");
    assert_eq!(threads.caller_of(helper), None);
}
