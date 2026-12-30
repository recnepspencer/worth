//! A producer that reads a snapshot it captured, instead of the confined
//! reads it was handed, refuses in every build: from its own thread or a
//! helper of its work, on the plain and the persisted doors, and even where
//! it handled the refusal. Nothing it answered is kept, and a read made
//! beside it on another thread is unaffected.

use crate::suite::one_job::{DemandOnce, PersistOnce};
use std::num::NonZeroUsize;
use std::sync::Barrier;
use std::thread;

use worth_query_host::{
    Error, ExecutionRequestPolicy, PinnedSnapshot, RamDisk, RamMedia, Reading, Run,
};

use crate::suite::fixture::{
    budget, config, editor_home, open_on, part, principal, Cad, Edit, PartCount, PartsByName,
    EDITOR,
};

fn unconfined<T: std::fmt::Debug>(answer: Result<T, Error>) {
    assert!(matches!(answer, Err(Error::UnconfinedRead)), "{answer:?}");
}

fn count(pin: &PinnedSnapshot<Cad>) -> Result<u64, Error> {
    Ok(pin.query(PartsByName)?.rows().len() as u64)
}

fn confined_count(pin: &PinnedSnapshot<Cad>, reading: Reading<'_>) -> u64 {
    pin.ask_once::<PartCount>(reading, |reads, _| {
        Ok(reads.query(PartsByName)?.rows().len() as u64)
    })
    .unwrap()
}

#[test]
fn a_plain_producer_refuses_an_outer_read_and_recovers() {
    let (_home, editor) = editor_home();
    let pin = editor.pin().unwrap();
    let reading = Reading::whole_tables(b"plain guard");
    unconfined(pin.ask_once::<PartCount>(reading, |_, _| Ok(count(&pin)?)));
    assert_eq!(count(&pin).unwrap(), 0);
    assert_eq!(confined_count(&pin, reading), 0);
}

#[test]
fn a_producer_that_handles_the_refusal_still_answers_nothing() {
    let (_home, editor) = editor_home();
    let pin = editor.pin().unwrap();
    let reading = Reading::whole_tables(b"swallowed");
    let swallowed = pin.ask_once::<PartCount>(reading, |_, _| Ok(count(&pin).unwrap_or(7)));
    unconfined(swallowed);
    assert_eq!(confined_count(&pin, reading), 0, "7 was never kept");
}

#[test]
fn a_producer_nested_on_its_outer_pin_refuses_before_it_can_cycle() {
    let (_home, editor) = editor_home();
    let pin = editor.pin().unwrap();
    let same = Reading::whole_tables(b"self");
    unconfined(pin.ask_once::<PartCount>(same, |_, _| {
        Ok(pin.ask_once::<PartCount>(same, |_, _| Ok(1))?)
    }));
    assert_eq!(confined_count(&pin, same), 0);
}

#[test]
fn a_persisted_producer_refuses_an_outer_read_and_recovers() {
    let (home, editor) = editor_home();
    let pin = editor.pin().unwrap();
    let reading = Reading::whole_tables(b"guard");
    let refused = home
        .memo_writer()
        .save::<PartCount>(&pin, reading, |_, _| Ok(count(&pin)?));
    unconfined(refused);
    assert_eq!(count(&pin).unwrap(), 0);
    let kept = home.save::<PartCount>(&pin, reading, |reads, _| {
        Ok(reads.query(PartsByName)?.rows().len() as u64)
    });
    assert_eq!(kept.unwrap(), 0);
}

#[test]
fn a_producers_helper_thread_reads_no_outer_snapshot() {
    let four = ExecutionRequestPolicy::Automatic(NonZeroUsize::new(4).unwrap());
    let home = open_on(RamMedia::new(&RamDisk::new()), config().workers(four));
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let job = editor
        .compute_job(
            budget(1_000, 1 << 20),
            worth_query_host::CancellationSource::new().token(),
        )
        .unwrap();
    let here = thread::current().id();
    let tried = job.run(|ctx| {
        let pin = ctx.snapshot();
        let read = |within: bool| {
            // Both pieces run at once, so one of them is a helper's.
            let both = Barrier::new(2);
            ctx.work().map_ordered(&[0u8, 1], |_, _| {
                both.wait();
                let at = thread::current().id();
                if at != here {
                    let refused = matches!(count(pin), Err(Error::UnconfinedRead));
                    assert_eq!(refused, within);
                }
                Ok::<_, Error>(at)
            })
        };
        let threads = read(false)?;
        assert!(threads.iter().any(|at| *at != here), "a helper ran a piece");
        // Only the helper reads. Its handled refusal must poison the producer.
        let reading = Reading::whole_tables(b"fan out");
        unconfined(pin.ask_once::<PartCount>(reading, |_, _| Ok(read(true).map(|_| 0)?)));
        // The helpers are free again once the producer has ended.
        read(false).map(drop)
    });
    tried.unwrap();
}

#[test]
fn a_reader_beside_a_running_producer_still_reads_its_snapshot() {
    let (_home, editor) = editor_home();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |d| {
            d.insert(part("p", 1, 0))
        })
        .unwrap();
    let pin = editor.pin().unwrap();
    let (reading, within) = (Reading::whole_tables(b"beside"), Barrier::new(2));
    thread::scope(|scope| {
        let beside = scope.spawn(|| {
            within.wait();
            let seen = count(&pin);
            within.wait();
            seen
        });
        let produced = pin.ask_once::<PartCount>(reading, |_, _| {
            within.wait();
            within.wait();
            Ok(3)
        });
        assert_eq!(beside.join().unwrap().unwrap(), 1);
        assert_eq!(produced.unwrap(), 3);
    });
}

#[test]
fn sibling_producers_on_one_pin_run_once_each() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let two = ExecutionRequestPolicy::Automatic(NonZeroUsize::new(2).unwrap());
    let home = open_on(RamMedia::new(&RamDisk::new()), config().workers(two));
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let job = editor
        .compute_job(
            budget(1_000, 1 << 20),
            worth_query_host::CancellationSource::new().token(),
        )
        .unwrap();
    let attempts = [AtomicUsize::new(0), AtomicUsize::new(0)];
    let calls = [AtomicUsize::new(0), AtomicUsize::new(0)];
    let (answers, _) = job
        .run(|ctx| {
            let pin = ctx.snapshot();
            let caller = thread::current().id();
            let both = Barrier::new(2);
            ctx.work().map_ordered(&[0usize, 1], |_, &key| {
                assert_eq!(attempts[key].fetch_add(1, Ordering::Relaxed), 0, "retry");
                let reading = Reading::whole_tables(if key == 0 { b"left" } else { b"right" });
                let produce = || {
                    calls[key].fetch_add(1, Ordering::Relaxed);
                    Ok(key as u64)
                };
                // Keep the caller inside its callback for the helper's entire read.
                let answer = if thread::current().id() == caller {
                    pin.ask_once::<PartCount>(reading, |_, _| {
                        both.wait();
                        both.wait();
                        produce()
                    })
                } else {
                    both.wait();
                    let answer = pin.ask_once::<PartCount>(reading, |_, _| produce());
                    both.wait();
                    answer
                };
                Ok::<_, Error>(answer)
            })
        })
        .unwrap();
    assert!(matches!(answers.as_slice(), [Ok(0), Ok(1)]), "{answers:?}");
    assert_eq!(calls.map(AtomicUsize::into_inner), [1, 1]);
}
