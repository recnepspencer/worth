//! Reports are volatile. Only a decision made while its inputs are still
//! current crosses the publication fence.
use worth_query_ops::{OpsDraftAdvancedExt, OpsSessionExt};
mod authority;
mod branches;
mod publication;

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityId, EntityRef, RebacPolicy, Timestamp,
    WorthBinaryValue, WorthEntity, WorthObservedChannel,
};
use worth_query_host::{Error, Home, HomeId, IdempotencyKey, Session, SnapshotRead, MAIN};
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
pub(super) struct Health {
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
pub(super) struct Worker {
    allocated: u32,
}

#[derive(Clone, Default)]
pub(super) struct CellHooks {
    pub(super) on_after_require: Arc<Mutex<Option<Box<dyn FnMut() -> Result<(), Error> + Send>>>>,
    pub(super) observed: Arc<Mutex<Option<Health>>>,
    pub(super) saw_disclosed: Arc<AtomicBool>,
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "cell.assign_op")]
#[repr(u8)]
pub(super) enum AssignOp {
    PlaceWorker {
        who_bytes: [u8; 16],
    } = 1,
    AssignFromHealth {
        row: EntityRef<Worker>,
        write: bool,
        run_hook: bool,
    } = 2,
    RequireHealth {
        subject_bytes: [u8; 16],
        run_hook_before: bool,
        run_hook_after: bool,
    } = 3,
    DeleteWorker {
        row: EntityRef<Worker>,
    } = 4,
    SetAllocated {
        row: EntityRef<Worker>,
        value: u32,
    } = 5,
    CheckLabelAndHealth {
        row: EntityRef<Worker>,
    } = 6,
    Panic = 7,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.assign_out",version=1,life=owner)]
pub(super) struct AssignOut {
    pub(super) worker: Option<EntityRef<Worker>>,
}

#[worth_query_host::action(name = "cell.assign", reads(Health, Label), writes(Worker), with = CellHooks)]
fn assign(
    d: &mut worth_query_host::Draft<'_, Cell, Assign>,
    hooks: &CellHooks,
    op: AssignOp,
) -> Result<AssignOut, Error> {
    let mut out = AssignOut::default();
    match op {
        AssignOp::PlaceWorker { who_bytes } => {
            let who = EntityId::from_le_bytes(who_bytes);
            out.worker = Some(d.place_principal(who, Worker { allocated: 0 })?);
        }
        AssignOp::AssignFromHealth {
            row,
            write,
            run_hook,
        } => {
            let report = d.require_fresh::<Health>(row.id())?;
            if write {
                d.set(row, Worker::ALLOCATED, report.free_millis)?;
            }
            if run_hook && let Some(ref mut f) = *hooks.on_after_require.lock().unwrap() {
                f()?;
            }
            *hooks.observed.lock().unwrap() = Some(report);
        }
        AssignOp::RequireHealth {
            subject_bytes,
            run_hook_before,
            run_hook_after,
        } => {
            if run_hook_before && let Some(ref mut f) = *hooks.on_after_require.lock().unwrap() {
                f()?;
            }
            let report = d.require_fresh::<Health>(EntityId::from_le_bytes(subject_bytes))?;
            hooks.saw_disclosed.store(true, Ordering::SeqCst);
            if run_hook_after && let Some(ref mut f) = *hooks.on_after_require.lock().unwrap() {
                f()?;
            }
            *hooks.observed.lock().unwrap() = Some(report);
        }
        AssignOp::DeleteWorker { row } => {
            d.delete(row)?;
        }
        AssignOp::SetAllocated { row, value } => {
            d.set(row, Worker::ALLOCATED, value)?;
        }
        AssignOp::CheckLabelAndHealth { row } => {
            let a = d.require_fresh::<Label>(row.id())?;
            let b = d.require_fresh::<Health>(row.id())?;
            assert_eq!(a, d.require_fresh::<Label>(row.id())?);
            if let Some(ref mut f) = *hooks.on_after_require.lock().unwrap() {
                f()?;
            }
            d.set(row, Worker::ALLOCATED, b.free_millis)?;
        }
        AssignOp::Panic => panic!("replayed body"),
    }
    Ok(out)
}

worth_program! {
    struct Cell;
    name: "cell.program",
    resources: [CellHooks],
    declare: [Health, Label, Worker, Assign],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const KEYED: Option<worth_query_host::IdempotencyKey> = Some(IdempotencyKey::unbounded([1; 32]));

fn config(id: HomeId, clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(id, clock.clone(), CursorKey::new([7; 32]))
}

struct World {
    disk: RamDisk,
    clock: Arc<ManualClock>,
    hooks: CellHooks,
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
        let hooks = CellHooks::default();
        let config = HomeConfig::new(HOME, authority, CursorKey::new([7; 32]));
        let home = worth_query_open::HomeBuilder::<Cell>::new(RamMedia::new(&disk), config)
            .provide(hooks.clone())
            .open()
            .unwrap()
            .0;
        let planner = home.session(principal(&home, "planner", OWNER)).unwrap();
        let worker = home.session(entrant(&home, "worker")).unwrap();
        let (out, receipt) = planner
            .observe_publication(|session| {
                session.act(Assign {
                    op: AssignOp::PlaceWorker {
                        who_bytes: worker.principal().to_le_bytes(),
                    },
                })
            })
            .map(|(made, receipt)| (made, receipt.unwrap()))
            .unwrap();
        let row = out.worker.unwrap();
        Self {
            disk,
            clock,
            hooks,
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
        run: Option<worth_query_host::IdempotencyKey>,
        after: Option<Box<dyn FnMut() -> Result<(), Error> + Send>>,
    ) -> Result<(AssignOut, worth_query_host::Receipt), Error> {
        let run_hook = after.is_some();
        *self.hooks.on_after_require.lock().unwrap() = after;
        let request = Assign {
            op: AssignOp::AssignFromHealth {
                row: self.row,
                write: true,
                run_hook,
            },
        };
        let result = self
            .planner
            .observe_publication(|s| match run {
                Some(key) => s.act_keyed(key, request),
                None => s.act(request),
            })
            .map(|(id, publication)| (id, publication.unwrap()));
        *self.hooks.on_after_require.lock().unwrap() = None;
        result.map_err(Error::from)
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
    let (_, receipt) = w.assign(None, None).unwrap();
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
    let answer = session.act(Assign {
        op: AssignOp::RequireHealth {
            subject_bytes: subject.to_le_bytes(),
            run_hook_before: false,
            run_hook_after: false,
        },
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
    w.assign(None, None).unwrap();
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
    w.assign(KEYED, None).unwrap();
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
            .provide(CellHooks::default())
            .open()
            .unwrap()
            .0;
    let planner = home.session(id).unwrap();
    assert_eq!(
        planner.observed::<Health>(row.id()).unwrap(),
        ObservedValue::Absent
    );
    assert_eq!(planner.pin().unwrap().row(row).unwrap().allocated, 25);
    let request = Assign {
        op: AssignOp::AssignFromHealth {
            row,
            write: true,
            run_hook: false,
        },
    };
    let replay = match KEYED {
        Some(key) => planner.act_keyed(key, request),
        None => planner.act(request),
    };
    assert!(matches!(replay, Ok(_)));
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
    .provide(CellHooks::default())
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
