//! C1 (coordinator ruling 2026-11-20): a real Host Home killed after a
//! durable barrier of its graceful-close checkpoint publication reopens to its
//! pre-close durable state. A candidate root the close never published is
//! discarded by recovery, never settled as damage.
//!
//! The close's file barriers are measured on every run, never read from a
//! hard-coded map: the window starts at the first barrier a kill lands inside
//! the close and ends at the first barrier the close runs past. A kill at
//! every barrier of that window must reopen to the committed state.
use super::super::query_readmission::native_artifacts::operations::{balance, fresh_closed, set};
use std::sync::{atomic::AtomicBool, atomic::Ordering, Arc};
use worth_query_host::facade::{
    application_contribution::with_bootstrap_advancement_from_request,
    application_entry::WorthQueryApplicationMutationOutcome,
    application_installation::ApplicationBuildIdentity,
};
use worth_query_testkit_host::facade::host::{application_home as fixture, checkpoint_capture};
use worth_store::physical_runtime::certification::{MediaFaultDirective, MediaOperationRole};

const LOCATION: &str = "WORTH_CLOSE_CHECKPOINT_HOME";
const ORDINAL: &str = "WORTH_CLOSE_CHECKPOINT_ORDINAL";
const MARKERS: &str = "WORTH_CLOSE_CHECKPOINT_MARKERS";
const CHILD: &str = "process::application::interrupted_close::killed_checkpoint::close_kill_child";
/// The balance the child commits durably before it closes.
const COMMITTED: u64 = 4242;
/// The child's park announcement when the barrier fell inside its close.
const INSIDE_CLOSE: &[u8] = b"inside close";
/// Past every barrier the child's open, commit and close make.
const UNINTERRUPTED: u64 = 1_000_000;

fn build() -> ApplicationBuildIdentity {
    ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap()
}

/// Where a kill after one file barrier fell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fell {
    BeforeClose,
    /// Inside the close; whether it left a candidate root unpublished.
    InsideClose(bool),
    /// The close finished first.
    PastClose,
}

#[test]
fn a_close_killed_at_any_barrier_of_its_checkpoint_publication_reopens_to_the_committed_state() {
    assert_eq!(killed_at(UNINTERRUPTED), Fell::PastClose);
    let first = first_barrier(1, |fell| fell != Fell::BeforeClose);
    let end = first_barrier(first, |fell| fell == Fell::PastClose);
    assert!(end > first, "the close makes file barriers: {first}..{end}");
    let (mut inside, mut unpublished) = (0_u64, 0_usize);
    for barrier in first..end {
        // Ordinals drift by a few between runs at the window's edges; every
        // kill, wherever it fell, has already reopened to the committed state.
        if let Fell::InsideClose(left) = killed_at(barrier) {
            inside += 1;
            unpublished += usize::from(left);
        }
    }
    assert!(
        inside * 2 >= end - first,
        "most of the measured window {first}..{end} lies inside the close: {inside}"
    );
    assert!(
        unpublished > 0,
        "some kill in {first}..{end} leaves a candidate root without its manifest"
    );
}

/// The first barrier at or above `low` whose kill `reached` (monotone in the
/// barrier), found by doubling then bisecting.
fn first_barrier(low: u64, reached: impl Fn(Fell) -> bool) -> u64 {
    let (mut unreached, mut high, mut step) = (None, low, 16);
    while !reached(killed_at(high)) {
        unreached = Some(high);
        high = low + step;
        step *= 2;
        assert!(
            high < UNINTERRUPTED,
            "no barrier from {low} on reaches the close"
        );
    }
    let mut low = unreached.map_or(high, |below| below + 1);
    while low < high {
        let middle = low + (high - low) / 2;
        if reached(killed_at(middle)) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    high
}

/// Kill a fresh Home's close after its `barrier`th file barrier, then reopen
/// it: the committed balance is served and the recovered Home closes.
fn killed_at(barrier: u64) -> Fell {
    let directory = tempfile::tempdir().unwrap();
    let location = directory.path().join("home");
    let markers = directory.path().join("markers");
    std::fs::create_dir(&markers).unwrap();
    let lease = checkpoint_capture::lease(256 * 1024 * 1024);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    fresh_closed(&location, execution);
    let ordinal = std::path::PathBuf::from(barrier.to_string());
    let ready = markers.join("ready");
    let end = crate::killed_child::run_and_kill(
        CHILD,
        &[
            (LOCATION, location.as_path()),
            (MARKERS, markers.as_path()),
            (ORDINAL, ordinal.as_path()),
        ],
        &ready,
        &markers.join("finished"),
    );
    let fell = match end {
        crate::killed_child::ChildEnd::Finished => Fell::PastClose,
        crate::killed_child::ChildEnd::KilledAtPark
            if std::fs::read(&ready).unwrap() == INSIDE_CLOSE =>
        {
            Fell::InsideClose(unpublished_candidate_root(&location))
        }
        crate::killed_child::ChildEnd::KilledAtPark => Fell::BeforeClose,
    };
    let request = fixture::request(location, build(), Arc::default(), Arc::default());
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        request.open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap_or_else(|refused| panic!("barrier {barrier}: the killed close reopens: {refused:?}"));
    if fell != Fell::BeforeClose {
        assert_eq!(balance(home.runtime()), COMMITTED, "barrier {barrier}");
    }
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("barrier {barrier}: recovered close: {refused:?}"));
    fell
}

/// Whether media holds a root generation newer than the one the current
/// selector publishes: a candidate root the killed close never published,
/// whether it stopped among its frame writes (routing blocks without a
/// manifest) or after them, before its catalog replacement.
fn unpublished_candidate_root(location: &std::path::Path) -> bool {
    use worth_store_physical_format::{DurableRootSelector, RecordArtifactFile};
    let records = location.join("families").join("records");
    let selector = std::fs::read(records.join(RecordArtifactFile::CurrentRootSelector.file_name()))
        .unwrap();
    let published = DurableRootSelector::decode(&selector)
        .unwrap()
        .root_generation();
    let newest = std::fs::read_dir(records.join("roots"))
        .unwrap()
        .filter_map(|entry| {
            let name = entry.unwrap().file_name().into_string().unwrap();
            let generation = name.strip_prefix("root-")?.split(['-', '.']).next()?;
            u64::from_str_radix(generation, 16).ok()
        })
        .max();
    newest.is_some_and(|generation| generation > published)
}

#[test]
fn close_kill_child() {
    let Some(location) = std::env::var_os(LOCATION) else {
        return;
    };
    let markers = std::path::PathBuf::from(std::env::var_os(MARKERS).unwrap());
    let ordinal: u64 = std::env::var(ORDINAL).unwrap().parse().unwrap();
    let media = worth_store::physical_runtime::FilesystemMediaAdmission::certification(
        worth_store::physical_runtime::FilesystemAccessPosture::CoordinatedServiceAccount,
    );
    let authority = media.fault_schedule_authority();
    let gate = authority.pause_gate();
    let schedule = authority
        .schedule(vec![authority.rule(
            // Each durable barrier: file data and metadata reach the medium.
            MediaOperationRole::SynchronizeFileState,
            ordinal,
            MediaFaultDirective::PauseAfter(gate.clone()),
        )])
        .unwrap();
    let control =
        worth_store_testkit_application_oracle::facade::host_interruption::opening::control(
            |_| {},
            Some(media.with_fault_schedule(schedule)),
            None,
        );
    let request = fixture::request(location.into(), build(), Arc::default(), Arc::default())
        .with_opening_control_for_test(control);
    let closing = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let _watcher = {
        let (closing, done, markers) = (closing.clone(), done.clone(), markers.clone());
        std::thread::spawn(move || {
            while !done.load(Ordering::SeqCst) {
                if gate.reached_context().is_some() {
                    let phase: &[u8] = if closing.load(Ordering::SeqCst) {
                        INSIDE_CLOSE
                    } else {
                        b"before close"
                    };
                    crate::killed_child::announce(&markers.join("ready"), phase);
                    crate::killed_child::park();
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        })
    };
    let lease = checkpoint_capture::lease(256 * 1024 * 1024);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        request.open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap_or_else(|refused| panic!("the closed Home opens: {refused:?}"));
    assert!(matches!(
        set(home.runtime(), COMMITTED),
        WorthQueryApplicationMutationOutcome::Committed { .. }
    ));
    closing.store(true, Ordering::SeqCst);
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("uninterrupted close: {refused:?}"));
    done.store(true, Ordering::SeqCst);
    crate::killed_child::announce(&markers.join("finished"), b"closed");
    std::process::exit(0);
}
