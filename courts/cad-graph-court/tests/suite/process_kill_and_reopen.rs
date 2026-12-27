//! Real `FsMedia` crashes: a child process of this test binary works on a
//! home directory and dies by `abort` at a chosen point; the parent reopens
//! the same directory and checks exactly what survived, that recovery ran
//! no producer, that every open is a newer epoch, and that a claim the dead
//! process held is fenced and reconciled rather than sent again.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::{env, fs};

use cad_graph_court::{
    clock, config, face_box, reader, schema_observed, BOUNDS, FACE, READER, SCOPE, TAG,
};
use worth_home::{EffectDriver, Home, OpenReport};
use worth_relational::{
    DriverOutcome, EffectIntent, EffectPayload, EffectState, Error, IdempotencyKey, Tx, MAIN,
};
use worth_store::FsMedia;
use worth_value::{InlineBytes, Value};

const SCENARIO: &str = "CAD_GRAPH_COURT_CRASH_SCENARIO";
const DIRECTORY: &str = "CAD_GRAPH_COURT_CRASH_DIRECTORY";
const CHILD: &str = "suite::process_kill_and_reopen::a_spawned_child_dies_where_its_scenario_says";
/// The derived area of [`CRASH_BOX`]; the child's producer aborts on it.
const CRASH_AREA: i64 = 42 * 101;
const CRASH_BOX: [i64; 6] = [0, 0, 0, 42, 101, 1];

fn directory(name: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("process-kill")
        .join(name);
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    directory
}

fn open(directory: &Path, observe: impl Fn(i64) + Send + Sync + 'static) -> (Home, OpenReport) {
    Home::open(
        FsMedia::open(directory).unwrap(),
        schema_observed(observe),
        config(&clock()),
    )
    .unwrap()
}

/// Reopens `directory`, asserting that recovery computed nothing.
fn reopen(directory: &Path) -> (Home, OpenReport) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let opened = open(directory, move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "a healthy reopen runs no producer"
    );
    opened
}

/// Runs scenario `name` in a child process that must die, returning the
/// epochs and incarnations it printed.
fn crash(scenario: &str, directory: &Path) -> (u32, u64) {
    let output = Command::new(env::current_exe().unwrap())
        .args(["--exact", CHILD, "--nocapture", "--test-threads=1"])
        .env(SCENARIO, scenario)
        .env(DIRECTORY, directory)
        .output()
        .unwrap();
    let printed = String::from_utf8(output.stdout).unwrap();
    assert!(
        !output.status.success(),
        "the {scenario} child must die: {printed}"
    );
    let value = |name: &str| {
        printed
            .lines()
            .find_map(|line| line.split_once(name).map(|(_, value)| value))
            .unwrap_or_else(|| panic!("{name} missing in {printed}"))
            .trim()
            .to_owned()
    };
    (
        value("epoch=").parse().unwrap(),
        value("incarnation=").parse().unwrap(),
    )
}

fn tagged(tx: &mut Tx, tag: i64, bounds: Vec<Value>) -> Result<(), Error> {
    let face = tx.create(FACE, 0, SCOPE)?;
    tx.put(face, BOUNDS, bounds)?;
    tx.put(face, TAG, vec![Value::Int(tag)])
}

fn tag(home: &Home, tag: i64) {
    home.act(MAIN, |tx| tagged(tx, tag, face_box(0, tag as usize)))
        .unwrap();
}

/// The tags present on main, in order.
fn tags(home: &Home) -> Vec<i64> {
    let view = home.view(MAIN, READER, None).unwrap();
    (0..16)
        .filter(|tag| {
            view.ordered(TAG, 0, Value::Int(*tag)..=Value::Int(*tag))
                .unwrap()
                .len()
                == 1
        })
        .collect()
}

fn intent() -> EffectIntent {
    EffectIntent {
        destination: 7,
        operation: 1,
        payload: EffectPayload::Inline(InlineBytes::from_array(&[4, 2])),
        max_sends: None,
    }
}

#[test]
fn a_spawned_child_dies_where_its_scenario_says() {
    let (Ok(scenario), Ok(directory)) = (env::var(SCENARIO), env::var(DIRECTORY)) else {
        return;
    };
    let (home, report) = open(Path::new(&directory), |area| {
        if area == CRASH_AREA {
            std::process::abort();
        }
    });
    println!("epoch={}\nincarnation={}", report.epoch, report.incarnation);
    match scenario.as_str() {
        "before-sync" => {
            home.act(MAIN, reader).unwrap();
            tag(&home, 1);
            let gesture = home.begin_gesture(MAIN, None).unwrap();
            home.act(gesture, |tx| tagged(tx, 3, face_box(0, 3)))
                .unwrap();
            home.act(MAIN, |tx| tagged(tx, 2, CRASH_BOX.map(Value::Int).to_vec()))
                .unwrap();
        }
        "after-sync" => {
            home.act(MAIN, reader).unwrap();
            tag(&home, 1);
            let subscription = home.subscribe(MAIN, READER).unwrap();
            subscription.on_dirty(|| std::process::abort()).unwrap();
            tag(&home, 2);
        }
        "claimed" => {
            let effect = home
                .act(MAIN, |tx| {
                    tx.enqueue_effect(intent());
                    reader(tx)
                })
                .unwrap()
                .1
                .effects()[0];
            assert_eq!(home.due_effects(1).unwrap()[0].id(), effect);
            home.drive_effects(
                &Provider {
                    kill: true,
                    ..Provider::default()
                },
                1,
            )
            .unwrap();
        }
        "four" => {
            home.act(MAIN, reader).unwrap();
            (1..=4).for_each(|at| tag(&home, at));
        }
        "five" => {
            home.act(MAIN, reader).unwrap();
            (1..=5).for_each(|at| tag(&home, at));
        }
        _ => {}
    }
    std::process::abort();
}

#[test]
fn a_kill_before_the_wal_sync_loses_only_the_unacknowledged_commit() {
    let directory = directory("before-sync");
    let (epoch, _) = crash("before-sync", &directory);
    let (home, report) = reopen(&directory);
    assert_eq!(tags(&home), [1]);
    assert!(report.epoch > epoch);
}

#[test]
fn a_kill_after_the_sync_but_before_the_ack_keeps_the_commit() {
    let directory = directory("after-sync");
    let (epoch, _) = crash("after-sync", &directory);
    let (home, report) = reopen(&directory);
    assert_eq!(tags(&home), [1, 2]);
    assert!(report.epoch > epoch);
}

#[test]
fn a_torn_wal_tail_recovers_its_prefix_through_repeated_recovery() {
    let directory = directory("torn-tail");
    let (first, _) = crash("four", &directory);
    let last = fs::read_dir(directory.join("wal"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .max()
        .unwrap();
    // Append an unacknowledged torn tail past the durable manifest floor.
    fs::OpenOptions::new()
        .append(true)
        .open(&last)
        .unwrap()
        .write_all(&[0xA5; 19])
        .unwrap();
    let (second, _) = crash("opened", &directory);
    let (home, third) = reopen(&directory);
    assert_eq!(tags(&home), [1, 2, 3, 4]);
    tag(&home, 6);
    drop(home);
    let (home, fourth) = reopen(&directory);
    assert_eq!(tags(&home), [1, 2, 3, 4, 6]);
    assert!(first < second && second < third.epoch && third.epoch < fourth.epoch);
}

#[test]
fn a_truncated_acknowledged_wal_tail_refuses_without_mutating_the_log() {
    let directory = directory("truncated-acknowledged-tail");
    let _ = crash("five", &directory);
    let last = fs::read_dir(directory.join("wal"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .max()
        .unwrap();
    let length = fs::metadata(&last).unwrap().len();
    fs::OpenOptions::new()
        .write(true)
        .open(&last)
        .unwrap()
        .set_len(length - 5)
        .unwrap();
    let damaged = fs::read(&last).unwrap();
    let err = Home::open(
        FsMedia::open(&directory).unwrap(),
        schema_observed(|_| {}),
        config(&clock()),
    )
    .err()
    .expect("truncating an acknowledged WAL record must fail closed");
    assert!(
        matches!(err, Error::Store(worth_store::Error::Corrupt { .. })),
        "unexpected error: {err:?}"
    );
    assert_eq!(fs::read(&last).unwrap(), damaged);
}

/// Records every key it is asked to send or to reconcile.
#[derive(Default)]
struct Provider {
    kill: bool,
    sent: Mutex<Vec<IdempotencyKey>>,
    reconciled: Mutex<Vec<IdempotencyKey>>,
}

impl EffectDriver for Provider {
    fn dispatch(&self, send: &worth_home::Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        self.sent.lock().unwrap().push(*send.key());
        if self.kill {
            std::process::abort()
        }
        DriverOutcome::Completed
    }

    fn reconcile(&self, send: &worth_home::Probe<'_>) -> worth_relational::ReconcileOutcome {
        self.reconciled.lock().unwrap().push(*send.key());
        worth_relational::ReconcileOutcome::Confirmed
    }
}

#[test]
fn a_claim_left_in_flight_by_a_killed_process_is_reconciled_not_resent() {
    let directory = directory("claimed");
    let (epoch, incarnation) = crash("claimed", &directory);
    let (home, report) = reopen(&directory);
    let effect = home.effects().unwrap()[0].id();
    let EffectState::InFlight {
        incarnation: holder,
        ..
    } = home.effect(effect).unwrap().state()
    else {
        panic!("the durable claim survives the kill");
    };
    assert_eq!(holder.get(), incarnation);
    assert!(report.incarnation > incarnation && report.epoch > epoch);
    let provider = Provider::default();
    let drive = home.drive_effects(&provider, 8).unwrap();
    assert_eq!((drive.dispatched, drive.reconciled), (0, 1));
    assert!(provider.sent.lock().unwrap().is_empty());
    assert_eq!(
        *provider.reconciled.lock().unwrap(),
        [intent().key(home.home_id())]
    );
    assert_eq!(home.effect(effect).unwrap().state(), EffectState::Completed);
}
