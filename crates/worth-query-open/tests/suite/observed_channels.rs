//! Reports are volatile. Only a decision made while its inputs are still
//! current crosses the publication fence.
use worth_query_ops::{OpsCommittedExt, OpsDraftAdvancedExt, OpsSessionExt};
mod authority;
mod branches;
mod publication;

use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityId, EntityRef, RebacPolicy, Timestamp,
    WorthAction, WorthEntity, WorthObservedChannel,
};
use worth_query_host::{Acted, Error, Home, HomeId, Run, RunKey, Session, SnapshotRead, MAIN};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::{ObservedValue, ReportStatus};

use super::fixture::{clock, entrant, principal, text, HOME, OWNER};

#[derive(Debug, PartialEq, WorthObservedChannel)]
#[worth(
    name = "cell.health",
    max_entries = 2,
    max_bytes = 64,
    stale_after_micros = 15_000_000
)]
struct Health {
    free_millis: u32,
    ready: bool,
}

fn health(free_millis: u32) -> Health {
    Health {
        free_millis,
        ready: true,
    }
}

#[derive(Debug, PartialEq, WorthObservedChannel)]
#[worth(
    name = "cell.label",
    max_entries = 1,
    max_bytes = 16,
    stale_after_micros = 10
)]
struct Label(BoundedString<32>);

#[derive(WorthEntity)]
#[worth(name = "cell.worker", principal)]
struct Worker {
    allocated: u32,
}

#[derive(WorthAction)]
#[worth(name = "cell.assign", writes(Worker))]
struct Assign {}

worth_program! {
    struct Cell;
    name: "cell.program", entities: [Worker], actions: [Assign], observed: [Health, Label],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const KEYED: Option<worth_query_host::RunKey> =
    Some(RunKey::unbounded([1; 32]).with_request([2; 32]));

fn config(id: HomeId, clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(id, clock.clone(), CursorKey::new([7; 32]))
}

struct World {
    disk: RamDisk,
    clock: Arc<ManualClock>,
    home: Home<Cell>,
    planner: Session<Cell>,
    worker: Session<Cell>,
    row: EntityRef<Worker>,
    placed: u64,
}

impl World {
    fn new() -> Self {
        let clock = clock();
        Self::with_clock(clock.clone(), clock)
    }

    fn with_clock(clock: Arc<ManualClock>, authority: Arc<dyn worth_query_open::Clock>) -> Self {
        let disk = RamDisk::new();
        let config = HomeConfig::new(HOME, authority, CursorKey::new([7; 32]));
        let home = worth_query_open::HomeBuilder::<Cell>::new(RamMedia::new(&disk), config)
            .open()
            .unwrap()
            .0;
        let planner = home.session(principal(&home, "planner", OWNER)).unwrap();
        let worker = home.session(entrant(&home, "worker")).unwrap();
        let (row, receipt) = planner
            .act(Run::fresh(planner.principal(), Assign {}), |d, _| {
                d.place_principal(worker.principal(), Worker { allocated: 0 })
            })
            .and_then(Acted::executed)
            .unwrap();
        Self {
            disk,
            clock,
            home,
            planner,
            worker,
            row,
            placed: receipt.lsn(),
        }
    }

    fn read(&self) -> ObservedValue<Health> {
        self.planner.observed(self.row.id()).unwrap()
    }

    fn wait(&self, micros: u64) {
        self.clock.advance(Duration::from_micros(micros)).unwrap();
    }

    fn assign(
        &self,
        run: Option<worth_query_host::RunKey>,
        mut after: impl FnMut(),
    ) -> Result<Acted<()>, Error> {
        self.planner.act(
            {
                let request = Run::fresh(self.row, Assign {});
                match run {
                    Some(key) => request.with_request_key(key),
                    None => request,
                }
            },
            |draft, _| {
                let report = draft.require_fresh::<Health>(self.row.id())?;
                draft.set(self.row, Worker::ALLOCATED, report.free_millis)?;
                after();
                Ok(())
            },
        )
    }
}

#[test]
fn only_higher_sequences_replace_bytes_and_restart_the_deadline() {
    let w = World::new();
    let report = |seq, n| w.worker.report(seq, health(n));
    assert!(matches!(report(0, 1), Err(ref e) if e.code() == "HOST_INVALID_REPORT"));
    assert_eq!(w.read(), ObservedValue::Absent);
    assert_eq!(report(2, 80).unwrap(), ReportStatus::Accepted);
    let observed_at = w.home.clock().unwrap();
    w.wait(14_999_999);
    assert_eq!(report(2, 80).unwrap(), ReportStatus::Duplicate);
    assert!(matches!(report(2, 81), Err(ref e) if e.code() == "HOST_INVALID_REPORT"));
    assert_eq!(report(1, 70).unwrap(), ReportStatus::Superseded);
    assert_eq!(
        w.read(),
        ObservedValue::Fresh {
            value: health(80),
            observed_at
        }
    );
    let stale = ObservedValue::Stale {
        expired_at: Timestamp::from_unix_micros(observed_at.unix_micros() + 15_000_000),
    };
    w.wait(1);
    assert_eq!(w.read(), stale);
    w.wait(1);
    assert_eq!(report(2, 80).unwrap(), ReportStatus::Duplicate);
    assert_eq!(w.read(), stale);
    assert_eq!(report(u64::MAX, 10).unwrap(), ReportStatus::Accepted);
    assert_eq!(report(1, 9).unwrap(), ReportStatus::Superseded);
    assert_eq!(
        w.read(),
        ObservedValue::Fresh {
            value: health(10),
            observed_at: w.home.clock().unwrap()
        }
    );
}

#[test]
fn repeated_reports_keep_one_slot_and_consume_no_wal_positions() {
    let w = World::new();
    let head = w.planner.pin().unwrap().commit();
    let before = worth_query_ops::OpsHome::new(&w.home).media_counters();
    for seq in 1..=5000u32 {
        assert_eq!(
            w.worker.report(u64::from(seq), health(seq)).unwrap(),
            ReportStatus::Accepted
        );
    }
    // Exactly one of the two slots is still available, independent of
    // the number of reports the first worker made.
    assert_eq!(
        w.planner.report(1, health(12)).unwrap(),
        ReportStatus::Accepted
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .media_counters()
            .since(&before)
            .write_bytes,
        0
    );
    assert_eq!(w.planner.pin().unwrap().commit(), head);
    let (_, receipt) = w.assign(None, || {}).unwrap().executed().unwrap();
    assert_eq!(receipt.lsn(), w.placed + 1);
    assert_eq!(w.planner.pin().unwrap().row(w.row).unwrap().allocated, 5000);
    let extra = w.home.session(entrant(&w.home, "extra")).unwrap();
    assert!(matches!(
        extra.report(1, health(0)),
        Err(ref e) if e.code() == "HOST_OBSERVATION_CAPACITY"));
    assert_eq!(
        w.worker.report(5000, health(5000)).unwrap(),
        ReportStatus::Duplicate
    );
    assert_eq!(
        w.planner.report(1, health(12)).unwrap(),
        ReportStatus::Duplicate
    );
}

#[test]
fn oversized_reports_neither_claim_capacity_nor_replace_an_existing_value() {
    let w = World::new();
    let too_long = || Label(text("too long"));
    assert!(w.planner.report(1, too_long()).is_err());
    assert_eq!(
        w.worker.report(1, Label(text("abcd"))).unwrap(),
        ReportStatus::Accepted
    );
    assert!(w.worker.report(2, too_long()).is_err());
    assert_eq!(
        w.planner.observed::<Label>(w.row.id()).unwrap(),
        ObservedValue::Fresh {
            value: Label(text("abcd")),
            observed_at: w.home.clock().unwrap()
        }
    );
}

fn denied(session: &Session<Cell>, subject: EntityId) {
    assert!(
        matches!(session.observed::<Health>(subject), Err(ref __e) if __e.not_found() == Some(subject))
    );
    let answer = session.act(Run::fresh(subject, Assign {}), |d, _| {
        d.require_fresh::<Health>(subject)
    });
    assert!(matches!(answer, Err(ref __e) if __e.not_found() == Some(subject)));
}

#[test]
fn hidden_subjects_disclose_neither_liveness_nor_channel_pressure() {
    let w = World::new();
    let reader = w.home.session(entrant(&w.home, "denied")).unwrap();
    denied(&reader, w.row.id());
    w.worker.report(1, health(30)).unwrap();
    denied(&reader, w.row.id());
    w.planner.report(1, health(40)).unwrap();
    denied(&reader, w.row.id());
    w.wait(15_000_000);
    denied(&reader, w.row.id());
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(w.worker.principal())
        .unwrap();
    assert!(matches!(
        w.worker.report(2, health(99)),
        Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized));
}

#[test]
fn branch_and_environment_forks_and_rewinds_start_without_reports() {
    let w = World::new();
    w.worker.report(1, health(30)).unwrap();
    let (fork, _) = worth_query_ops::OpsHome::new(&w.home)
        .environment_fork(
            RamMedia::new(&RamDisk::new()),
            config(HomeId::from_bytes([99; 16]), &w.clock),
        )
        .unwrap();
    let reader = fork.session(w.planner.principal()).unwrap();
    assert_eq!(
        reader.observed::<Health>(w.row.id()).unwrap(),
        ObservedValue::Absent
    );
    let branch = w.planner.branches().create("other").unwrap();
    w.planner.branches().switch(branch).unwrap();
    assert_eq!(w.read(), ObservedValue::Absent);
    w.planner.branches().switch(MAIN).unwrap();
    w.assign(None, || {}).unwrap().executed().unwrap();
    assert!(matches!(w.read(), ObservedValue::Fresh { .. }));
    w.planner
        .history()
        .undo(&w.planner.branch_head().unwrap())
        .unwrap();
    assert_eq!(w.read(), ObservedValue::Absent);
    w.worker.report(1, health(12)).unwrap();
    w.planner
        .history()
        .redo(&w.planner.branch_head().unwrap())
        .unwrap();
    assert_eq!(w.read(), ObservedValue::Absent);
}

#[test]
fn recovery_and_keyed_replay_keep_only_the_durable_result() {
    let w = World::new();
    w.worker.report(1, health(25)).unwrap();
    worth_query_ops::OpsHome::new(&w.home).checkpoint().unwrap();
    w.assign(KEYED, || {}).unwrap().executed().unwrap();
    let World {
        disk,
        clock,
        row,
        planner,
        worker,
        home,
        ..
    } = w;
    let id = planner.principal();
    drop((planner, worker, home));
    disk.crash();
    let home =
        worth_query_open::HomeBuilder::<Cell>::new(RamMedia::new(&disk), config(HOME, &clock))
            .open()
            .unwrap()
            .0;
    let planner = home.session(id).unwrap();
    assert_eq!(
        planner.observed::<Health>(row.id()).unwrap(),
        ObservedValue::Absent
    );
    assert_eq!(planner.pin().unwrap().row(row).unwrap().allocated, 25);
    let replay = planner.act::<_, ()>(
        {
            let request = Run::fresh(row.id(), Assign {});
            match KEYED {
                Some(key) => request.with_request_key(key),
                None => request,
            }
        },
        |_, _| panic!("replayed body"),
    );
    assert!(matches!(replay, Ok(Acted::Replayed { .. })));
}

#[test]
fn deadline_overflow_preserves_the_last_accepted_sequence() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(
        i64::MAX - 15_000_000,
    )));
    let home = worth_query_open::HomeBuilder::<Cell>::new(
        RamMedia::new(&RamDisk::new()),
        config(HOME, &clock),
    )
    .open()
    .unwrap()
    .0;
    let worker = home.session(entrant(&home, "worker")).unwrap();
    assert_eq!(worker.report(1, health(1)).unwrap(), ReportStatus::Accepted);
    clock.advance(Duration::from_micros(1)).unwrap();
    assert!(matches!(
        worker.report(2, health(2)),
        Err(ref e) if e.code() == "HOST_INVALID_REPORT"));
    assert_eq!(
        worker.report(1, health(1)).unwrap(),
        ReportStatus::Duplicate
    );
}
