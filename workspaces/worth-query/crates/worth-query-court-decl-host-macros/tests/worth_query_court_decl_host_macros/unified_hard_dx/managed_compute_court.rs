//! A managed computation yields between bounded advances, holds nothing of the
//! Home while it steps or waits, and disposes its scratch on every exit.
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

use worth_query_host::facade::admission::authenticated_principal::{
    WorthQueryAdmissionClock, WorthQueryCancellationSource,
};
use worth_query_host::facade::application_contribution::{
    WorthQueryManagedComputationCheckpoint, WorthQueryManagedComputationDenial,
    WorthQueryManagedComputationInterruption,
};
use worth_query_host::facade::{
    ComputeProgress, ManagedComputeDenial, ManagedComputeHandle, ManagedComputeJob,
    ManagedComputeStep,
};

use super::courts::temp_home_path;
use super::desktop_workspace::support::{borrowed, open, owned, retire, set, task_state};

type Denial = WorthQueryManagedComputationDenial<&'static str>;

/// Buffers a computation holds between steps; counts each disposal.
struct Scratch {
    cells: Vec<u64>,
    disposed: Arc<AtomicUsize>,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        self.disposed.fetch_add(1, Ordering::SeqCst);
    }
}

/// Squares four cells, one per step, running `during` inside each step.
struct Tessellation<During> {
    scratch: Scratch,
    during: During,
}

impl<During> ManagedComputeJob for Tessellation<During>
where
    During: FnMut(u64) -> Result<(), Denial> + 'static,
{
    type Output = u64;
    type Stopped = &'static str;

    fn step(
        &mut self,
        checkpoint: &mut WorthQueryManagedComputationCheckpoint<'_>,
    ) -> Result<ManagedComputeStep<u64>, Denial> {
        let cell = self.scratch.cells.len() as u64 + 1;
        (self.during)(cell)?;
        checkpoint.poll()?;
        self.scratch.cells.push(cell * cell);
        Ok(if cell == 4 {
            ManagedComputeStep::Complete(self.scratch.cells.iter().sum())
        } else {
            ManagedComputeStep::Progress {
                percent: cell as u8 * 25,
                work: 10,
            }
        })
    }
}

fn tessellation<During>(during: During) -> (Tessellation<During>, Arc<AtomicUsize>) {
    let disposed = Arc::new(AtomicUsize::new(0));
    let scratch = Scratch {
        cells: Vec::new(),
        disposed: disposed.clone(),
    };
    (Tessellation { scratch, during }, disposed)
}

fn disposals(disposed: &AtomicUsize) -> usize {
    disposed.load(Ordering::SeqCst)
}

/// Asks another thread to commit and waits a bounded time for its answer.
fn commit_elsewhere(ask: &Sender<u64>, committed: &Receiver<()>, step: u64) {
    ask.send(step).unwrap();
    committed
        .recv_timeout(Duration::from_secs(10))
        .expect("a step holds no lock a commit needs");
}

fn complete_beside_commits(directory: Option<&Path>) {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(directory, &clock);
    let editor = owned(&home, &clock);
    let (ask, asked) = channel::<u64>();
    let (answer, committed) = channel();
    let editing = std::thread::spawn(move || {
        for step in asked {
            let state = if step % 2 == 0 { "OPEN" } else { "DONE" };
            editor
                .try_with_session(|call| call.run(set(1, state)))
                .unwrap();
            answer.send(()).unwrap();
        }
        editor
    });
    let (job, disposed) = tessellation(move |step| {
        commit_elsewhere(&ask, &committed, step);
        Ok(())
    });

    let mut handle = borrowed(&home, &clock).compute().start_managed(job);
    let frame = |handle: &mut ManagedComputeHandle<_>, units| {
        let session = borrowed(&home, &clock);
        let mut budget = session.compute().budget(units);
        let progress = handle.advance(&mut budget).unwrap();
        (progress, budget.remaining())
    };
    assert_eq!(frame(&mut handle, 10), (ComputeProgress::Yielded(25), 0));
    assert_eq!(frame(&mut handle, 10), (ComputeProgress::Yielded(50), 0));
    assert_eq!(disposals(&disposed), 0);
    assert!(!handle.is_ended());

    // One unit past the third step also funds the fourth, which completes.
    assert_eq!(
        frame(&mut handle, 11),
        (ComputeProgress::Completed(1 + 4 + 9 + 16), 1)
    );
    assert!(handle.is_ended());
    assert_eq!(disposals(&disposed), 1);
    let session = borrowed(&home, &clock);
    assert!(matches!(
        handle.advance(&mut session.compute().budget(10)),
        Err(ManagedComputeDenial::Ended)
    ));
    let editor = editing.join().unwrap();
    assert_eq!(task_state(&editor, 1), "OPEN", "every step's commit landed");
    drop((session, editor));
    retire(home);
}

#[test]
fn a_memory_job_yields_per_budget_beside_commits_and_completes_exactly() {
    complete_beside_commits(None);
}

#[test]
fn a_directory_job_yields_per_budget_beside_commits_and_completes_exactly() {
    let path = temp_home_path("managed-compute");
    complete_beside_commits(Some(&path));
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_parked_job_holds_no_home_and_cancel_disposes_its_scratch() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let (job, disposed) = tessellation(|_| Ok(()));
    let mut handle = borrowed(&home, &clock).compute().start_managed(job);
    for percent in [25, 50] {
        let session = borrowed(&home, &clock);
        assert_eq!(
            handle.advance(&mut session.compute().budget(1)).unwrap(),
            ComputeProgress::Yielded(percent)
        );
    }
    retire(home);
    assert_eq!(disposals(&disposed), 0);
    handle.cancel();
    assert_eq!(disposals(&disposed), 1);
}

#[test]
fn a_session_cancelled_in_the_third_step_stops_the_job_and_disposes_its_scratch() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let stop = Arc::new(WorthQueryCancellationSource::new());
    let session = borrowed(&home, &clock).with_cancellation(stop.token());
    let trip = stop.clone();
    let (job, disposed) = tessellation(move |step| {
        if step == 3 {
            trip.cancel();
        }
        Ok(())
    });
    let mut handle = session.compute().start_managed(job);
    let mut budget = session.compute().budget(20);
    assert_eq!(
        handle.advance(&mut budget).unwrap(),
        ComputeProgress::Yielded(50)
    );
    let mut budget = session.compute().budget(20);
    assert!(matches!(
        handle.advance(&mut budget),
        Err(ManagedComputeDenial::Computation(Denial::Interrupted(
            WorthQueryManagedComputationInterruption::Cancelled
        )))
    ));
    assert_eq!(budget.remaining(), 20, "the stopped step did no work");
    assert!(handle.is_ended());
    assert_eq!(disposals(&disposed), 1);
    drop(budget);
    drop((handle, session));
    retire(home);
}

#[test]
fn a_session_stopped_before_a_step_leaves_the_job_for_another_session() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let (job, disposed) = tessellation(|_| Ok(()));
    let stop = WorthQueryCancellationSource::new();
    stop.cancel();
    let stopped = borrowed(&home, &clock).with_cancellation(stop.token());
    let mut handle = stopped.compute().start_managed(job);
    handle
        .advance(&mut stopped.compute().budget(40))
        .expect_err("a cancelled session funds no step");
    assert!(!handle.is_ended());
    assert_eq!(disposals(&disposed), 0);

    let session = borrowed(&home, &clock);
    assert_eq!(
        handle.advance(&mut session.compute().budget(40)).unwrap(),
        ComputeProgress::Completed(30)
    );
    drop((handle, stopped, session));
    retire(home);
}

#[test]
fn a_refusing_or_panicking_step_disposes_the_job() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let session = borrowed(&home, &clock);

    let (job, disposed) = tessellation(|_| Err(Denial::Owner("degenerate face")));
    let mut handle = session.compute().start_managed(job);
    assert!(matches!(
        handle.advance(&mut session.compute().budget(1)),
        Err(ManagedComputeDenial::Computation(Denial::Owner(
            "degenerate face"
        )))
    ));
    assert!(handle.is_ended());
    assert_eq!(disposals(&disposed), 1);

    let (job, disposed) = tessellation(|_| panic!("a bug inside a step"));
    let mut handle = session.compute().start_managed(job);
    assert!(matches!(
        handle.advance(&mut session.compute().budget(1)),
        Err(ManagedComputeDenial::Computation(Denial::Panicked))
    ));
    assert!(handle.is_ended());
    assert_eq!(disposals(&disposed), 1);

    drop(session);
    retire(home);
}
