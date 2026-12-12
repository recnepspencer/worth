//! Reports are volatile. Only a decision made while its inputs are still
//! current crosses the publication fence.
mod publication;

use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, WorthAction,
    WorthObservedChannel, WorthSchema,
};
use worth_query_host::{
    Acted, CursorKey, Error, Home, HomeConfig, HomeId, ManualClock, ObservedValue, PrincipalId,
    RamDisk, RamMedia, ReportStatus, Run, RunKey, Session, Timestamp, MAIN,
};

use super::fixture::{clock, entrant, principal, text, HOME, OWNER};

#[derive(Debug, PartialEq, WorthObservedChannel)]
#[worth(
    observed = "cell.health",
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
    observed = "cell.label",
    max_entries = 1,
    max_bytes = 16,
    stale_after_micros = 10
)]
struct Label(BoundedString<32>);

#[derive(WorthSchema)]
#[worth(entity = "cell.worker", principal)]
struct Worker {
    allocated: u32,
}

#[derive(WorthAction)]
#[worth(action = "cell.assign", writes(Worker))]
struct Assign {}

worth_program! {
    struct Cell;
    name: "cell.program", entities: [Worker], actions: [Assign], observed: [Health, Label],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const KEYED: Run = Run::Keyed {
    key: RunKey::unbounded([1; 32]),
    request: [2; 32],
};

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
        let disk = RamDisk::new();
        let clock = clock();
        let home = Home::<Cell>::open(RamMedia::new(&disk), config(HOME, &clock))
            .unwrap()
            .0;
        let planner = home.session(principal(&home, "planner", OWNER)).unwrap();
        let worker = home.session(entrant(&home, "worker")).unwrap();
        let (row, receipt) = planner
            .act::<Assign, _>(Run::Fresh, planner.principal(), None, |d| {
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

    fn assign(&self, run: Run, mut after: impl FnMut()) -> Result<Acted<()>, Error> {
        self.planner
            .act::<Assign, _>(run, self.row.id(), None, |draft| {
                let report = draft.require_fresh::<Health>(self.row.id())?;
                draft.set(self.row, Worker::ALLOCATED, report.free_millis)?;
                after();
                Ok(())
            })
    }
}

#[test]
fn undeclared_channels_are_refused_on_every_door() {
    trybuild::TestCases::new().compile_fail("tests/suite/ui/undeclared_channel.rs");
}

#[test]
fn only_higher_sequences_replace_bytes_and_restart_the_deadline() {
    let w = World::new();
    let report = |seq, n| w.worker.report(seq, health(n));
    assert!(matches!(report(0, 1), Err(Error::InvalidReport)));
    assert_eq!(w.read(), ObservedValue::Absent);
    assert_eq!(report(2, 80).unwrap(), ReportStatus::Accepted);
    let observed_at = w.home.clock().unwrap();
    w.wait(14_999_999);
    assert_eq!(report(2, 80).unwrap(), ReportStatus::Duplicate);
    assert!(matches!(report(2, 81), Err(Error::InvalidReport)));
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
    let before = w.home.media_counters();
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
    assert_eq!(w.home.media_counters().since(&before).write_bytes, 0);
    assert_eq!(w.planner.pin().unwrap().commit(), head);
    let (_, receipt) = w.assign(Run::Fresh, || {}).unwrap().executed().unwrap();
    assert_eq!(receipt.lsn(), w.placed + 1);
    assert_eq!(w.planner.pin().unwrap().row(w.row).unwrap().allocated, 5000);
    let extra = w.home.session(entrant(&w.home, "extra")).unwrap();
    assert!(matches!(
        extra.report(1, health(0)),
        Err(Error::ObservationCapacity)
    ));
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

fn denied(session: &Session<Cell>, subject: PrincipalId) {
    assert!(
        matches!(session.observed::<Health>(subject), Err(Error::NotFound(id)) if id == subject)
    );
    let answer = session.act::<Assign, _>(Run::Fresh, subject, None, |d| {
        d.require_fresh::<Health>(subject)
    });
    assert!(matches!(answer, Err(Error::NotFound(id)) if id == subject));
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
    w.home
        .governance()
        .deactivate_principal(w.worker.principal())
        .unwrap();
    assert!(matches!(
        w.worker.report(2, health(99)),
        Err(Error::Authz(_))
    ));
}

#[test]
fn branch_and_environment_forks_and_rewinds_start_without_reports() {
    let w = World::new();
    w.worker.report(1, health(30)).unwrap();
    let (fork, _) = w
        .home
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
    w.assign(Run::Fresh, || {}).unwrap().executed().unwrap();
    assert!(matches!(w.read(), ObservedValue::Fresh { .. }));
    w.planner.history().undo().unwrap();
    assert_eq!(w.read(), ObservedValue::Absent);
    w.worker.report(1, health(12)).unwrap();
    w.planner.history().redo().unwrap();
    assert_eq!(w.read(), ObservedValue::Absent);
}

#[test]
fn recovery_and_keyed_replay_keep_only_the_durable_result() {
    let w = World::new();
    w.worker.report(1, health(25)).unwrap();
    w.home.checkpoint().unwrap();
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
    let home = Home::<Cell>::open(RamMedia::new(&disk), config(HOME, &clock))
        .unwrap()
        .0;
    let planner = home.session(id).unwrap();
    assert_eq!(
        planner.observed::<Health>(row.id()).unwrap(),
        ObservedValue::Absent
    );
    assert_eq!(planner.pin().unwrap().row(row).unwrap().allocated, 25);
    let replay = planner.act::<Assign, ()>(KEYED, row.id(), None, |_| panic!("replayed body"));
    assert!(matches!(replay, Ok(Acted::Replayed { .. })));
}

#[test]
fn deadline_overflow_preserves_the_last_accepted_sequence() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(
        i64::MAX - 15_000_000,
    )));
    let home = Home::<Cell>::open(RamMedia::new(&RamDisk::new()), config(HOME, &clock))
        .unwrap()
        .0;
    let worker = home.session(entrant(&home, "worker")).unwrap();
    assert_eq!(worker.report(1, health(1)).unwrap(), ReportStatus::Accepted);
    clock.advance(Duration::from_micros(1)).unwrap();
    assert!(matches!(
        worker.report(2, health(2)),
        Err(Error::InvalidReport)
    ));
    assert_eq!(
        worker.report(1, health(1)).unwrap(),
        ReportStatus::Duplicate
    );
}

#[test]
fn deleted_branches_release_capacity_without_displacing_a_live_slot() {
    let w = World::new();
    w.worker.report(1, health(20)).unwrap();
    let branch = w.planner.branches().create("sandbox").unwrap();
    w.worker.branches().switch(branch).unwrap();
    assert_eq!(
        w.worker.report(1, health(30)).unwrap(),
        ReportStatus::Accepted
    );
    w.worker.branches().switch(MAIN).unwrap();
    assert!(matches!(
        w.planner.report(1, health(40)),
        Err(Error::ObservationCapacity)
    ));
    w.planner.branches().delete("sandbox").unwrap();
    assert_eq!(
        w.planner.report(1, health(40)).unwrap(),
        ReportStatus::Accepted
    );
    assert_eq!(
        w.worker.report(1, health(20)).unwrap(),
        ReportStatus::Duplicate
    );
}
