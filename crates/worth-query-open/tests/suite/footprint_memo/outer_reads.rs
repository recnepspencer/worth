//! A recipe that reads a snapshot it captured, instead of the confined
//! reads it was handed, refuses in every build: from its own thread or a
//! helper of its work, on the plain and the persisted doors, and even where
//! it handled the refusal. Nothing it answered is kept, and a read made
//! beside it on another thread is unaffected.

use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use std::num::NonZeroUsize;
use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use worth_query_ops::PinnedSnapshotOpsExt;

use worth_query_host::{Error, Home, PinnedSnapshot, Run, SnapshotRead};
use worth_query_open::{ExecutionRequestPolicy, RamDisk, RamMedia};

use crate::suite::fixture::{
    budget, config, count_parts, counting_home, principal, Cad, Count, Interlude, PartCount,
    PartsByName, EDITOR,
};

fn unconfined<T: std::fmt::Debug>(answer: Result<T, Error>) {
    assert!(
        matches!(answer, Err(ref e) if e.code() == "HOST_UNCONFINED_READ"),
        "{answer:?}"
    );
}

fn count(pin: &PinnedSnapshot<Cad>) -> Result<u64, Error> {
    Ok(pin.query(PartsByName)?.rows().len() as u64)
}

/// A pin the installed recipe reads instead of what it is handed, while the
/// test leaves one there.
type Captured = Arc<Mutex<Option<Arc<PinnedSnapshot<Cad>>>>>;

/// `Page` asks the captured pin and passes its refusal on, `All` answers
/// seven in its place, `Constant` asks the pin the same question, and
/// `Costly` has helpers alone read it.
fn capturing() -> (Home<Cad>, Arc<PinnedSnapshot<Cad>>, Captured) {
    let captured = Captured::default();
    let outer = captured.clone();
    let four = ExecutionRequestPolicy::Automatic(NonZeroUsize::new(4).unwrap());
    let media = RamMedia::new(&RamDisk::new());
    let home = counting_home(media, config().workers(four), move |c, asked| {
        let Some(pin) = outer.lock().unwrap().clone() else {
            return count_parts(c, asked);
        };
        match asked.count {
            Count::Page => Ok(count(&pin)?),
            Count::All => Ok(count(&pin).unwrap_or(7)),
            Count::Constant(_) => Ok(pin.once::<PartCount>(asked.clone())?),
            Count::Costly => c.with_work(|_, work| Ok(on_a_helper(work, &pin, true).map(|_| 0)?)),
            Count::First
            | Count::AtX(_)
            | Count::X(_)
            | Count::Cost(_)
            | Count::Exists(_)
            | Count::SumX(_)
            | Count::Slots(..)
            | Count::Sum(_)
            | Count::Below(..) => count_parts(c, asked),
        }
    });
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let pin = Arc::new(editor.pin().unwrap());
    (home, pin, captured)
}

/// Has a helper of `work` read `pin`, which it may only do outside a recipe.
fn on_a_helper(
    work: &worth_query_host::Work,
    pin: &PinnedSnapshot<Cad>,
    refused: bool,
) -> Result<Vec<thread::ThreadId>, Error> {
    let here = thread::current().id();
    // Both pieces run at once, so one of them is a helper's.
    let both = Barrier::new(2);
    work.map_ordered(&[0u8, 1], |_, _| {
        both.wait();
        let at = thread::current().id();
        if at != here {
            let unconfined = matches!(count(pin), Err(ref e) if e.code() == "HOST_UNCONFINED_READ");
            assert_eq!(unconfined, refused);
        }
        Ok::<_, Error>(at)
    })
}

#[test]
fn a_recipe_that_reads_an_outer_snapshot_refuses_and_nothing_of_it_is_kept() {
    let (home, pin, captured) = capturing();
    let writes = worth_query_ops::OpsHome::new(&home).media_counters().writes;
    for asked in [Count::Page, Count::All, Count::Constant(1)] {
        *captured.lock().unwrap() = Some(pin.clone());
        unconfined(pin.once::<PartCount>(asked.clone()));
        unconfined(home.save::<PartCount>(&pin, asked.clone()));
        assert_eq!(count(&pin).unwrap(), 0, "the pin itself reads on");
        *captured.lock().unwrap() = None;
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .memo_stats()
                .unwrap()
                .resident,
            0
        );
        assert_eq!(
            worth_query_ops::OpsHome::new(&home).media_counters().writes,
            writes
        );
    }
    for (asked, answer) in [(Count::Page, 0), (Count::All, 0), (Count::Constant(1), 1)] {
        assert_eq!(home.save::<PartCount>(&pin, asked).unwrap(), answer);
    }
}

#[test]
fn a_recipes_helper_thread_reads_no_outer_snapshot() {
    let (home, _, captured) = capturing();
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let pin = Arc::new(editor.pin().unwrap());
    *captured.lock().unwrap() = Some(pin.clone());
    let stop = worth_query_ops::CancellationSource::new().token();
    let job = editor
        .pin()
        .unwrap()
        .compute_job(budget(1_000, 1 << 20), stop)
        .unwrap();
    let here = thread::current().id();
    let tried = job.run(|ctx| {
        let threads = on_a_helper(ctx.work(), &pin, false)?;
        assert!(threads.iter().any(|at| *at != here), "a helper ran a piece");
        // Only the helper reads. Its handled refusal must poison the recipe.
        unconfined(ctx.ask::<PartCount>(&Count::Costly.into()));
        // The helpers are free again once the recipe has ended.
        on_a_helper(ctx.work(), &pin, false).map(drop)
    });
    tried.unwrap();
}

#[test]
fn a_reader_beside_a_running_recipe_still_reads_its_snapshot() {
    let interlude = Interlude::default();
    let hold = interlude.clone();
    let media = RamMedia::new(&RamDisk::new());
    let home = counting_home(media, config(), move |c, asked| {
        hold.pause();
        count_parts(c, asked)
    });
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("p"),
            x: 1,
            y: 0,
        }))
        .unwrap();
    let pin = editor.pin().unwrap();
    let answer = interlude.during(
        || pin.once::<PartCount>(Count::Constant(3)),
        || assert_eq!(count(&pin).unwrap(), 1),
    );
    assert_eq!(answer.unwrap(), 3);
}

#[test]
fn sibling_questions_on_one_pin_run_once_each_and_at_once() {
    let two = ExecutionRequestPolicy::Automatic(NonZeroUsize::new(2).unwrap());
    // Each recipe waits for the other to start, so both run at once.
    let both = Barrier::new(2);
    let media = RamMedia::new(&RamDisk::new());
    let home = counting_home(media, config().workers(two), move |c, asked| {
        both.wait();
        count_parts(c, asked)
    });
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let pin = editor.pin().unwrap();
    let stop = worth_query_ops::CancellationSource::new().token();
    let job = editor
        .pin()
        .unwrap()
        .compute_job(budget(1_000, 1 << 20), stop)
        .unwrap();
    let ask = || {
        job.run(|ctx| {
            let ask = |_: &_, key: &u64| pin.once::<PartCount>(Count::Constant(*key));
            ctx.work().map_ordered(&[0, 1], ask)
        })
    };
    let (answers, ran) = runs::<Cad, PartCount, _>(&home, &pin, ask);
    assert_eq!((answers.unwrap().0, ran), (vec![0, 1], 2));
}

#[test]
fn handled_snapshot_reads_match_the_settlement_boundary() {
    let (home, pin, captured) = capturing();
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let stop = worth_query_ops::CancellationSource::new().token();
    let job = editor
        .pin()
        .unwrap()
        .compute_job(budget(1_000, 1 << 20), stop)
        .unwrap();
    *captured.lock().unwrap() = Some(pin.clone());
    let before = count(&pin).is_ok();
    let caller = pin.once::<PartCount>(Count::All);
    assert!(
        matches!(caller, Err(ref e) if e.code() == "HOST_UNCONFINED_READ"),
        "{caller:?}"
    );
    let (helper, _) = job
        .run(|ctx| {
            let result = ctx.ask::<PartCount>(&Count::Costly.into());
            let answered = result.is_ok();
            unconfined(result);
            on_a_helper(ctx.work(), &pin, false)?;
            Ok::<_, Error>(answered)
        })
        .unwrap();
    let observed = [before, caller.is_ok(), helper, count(&pin).is_ok()];
    let lean = include_str!("../../../../../proofs/lean/HostSoundness/SettleBoundary.lean");
    let vector = format!("def readVector : List Bool := {observed:?}");
    assert!(lean.lines().any(|line| line == vector), "{vector}");
}
