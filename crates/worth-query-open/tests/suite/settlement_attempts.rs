//! What an operator's counters say settlements did, by what each settled
//! for. A preview counts apart from commits, landing what it worked out
//! counts no callback at all, and counters of different things never
//! subtract. A reader's own surfaces show none of it.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::{AttemptStats, Attempts};
use worth_relational::ProducerDefect;

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, ProducerRefusal, RebacPolicy, WorthEntity,
    WorthProducer, WorthQuery,
};
use worth_query_host::{
    Acted, BranchId, ChargedBytes, Draft, Error, Home, HomeId, PreparedPreview, Run, Session,
    SnapshotRead, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::CancellationSource;
use worth_query_ops::{Diagnostics, ProducerStats};

use super::fixture::{budget, clock, config, principal, OWNER, VIEWER};

#[derive(WorthEntity)]
#[worth(name = "depot.bay")]
pub struct Bay {
    pub pallets: u64,
    #[worth(sensitive)]
    pub value: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "depot.unloadable")]
pub enum Unloadable {
    #[worth(say = "nobody loads thirteen")]
    Thirteen,
}

/// Whether a bay is over half full: seldom changes when its pallets do.
#[derive(WorthProducer)]
#[worth(name = "depot.busy", subject = Bay, output = bool, refusal = Unloadable, reads(Bay::PALLETS))]
pub struct Busy;

/// Reads a field that only an editor may see.
#[derive(WorthProducer)]
#[worth(name = "depot.insured", subject = Bay, output = u64, reads(Bay::VALUE))]
pub struct Insured;

#[derive(WorthQuery)]
#[worth(name = "depot.bays", from = Bay, public, order_by(pallets))]
pub struct Bays;

#[worth_query_host::action(name = "depot.program.seed_bays", writes(Bay))]
pub fn seed_bays(
    d: &mut Draft<'_, Depot, SeedBays>,
) -> Result<(EntityRef<Bay>, EntityRef<Bay>), Error> {
    Ok((
        d.insert(Bay {
            pallets: 1,
            value: 5,
        })?,
        d.insert(Bay {
            pallets: 2,
            value: 6,
        })?,
    ))
}

#[worth_query_host::action(name = "depot.program.set_bay_pallets", writes(Bay::PALLETS))]
pub fn set_bay_pallets(
    d: &mut Draft<'_, Depot, SetBayPallets>,
    row: EntityRef<Bay>,
    value: u64,
) -> Result<(), Error> {
    d.set(row, Bay::PALLETS, value)
}

#[worth_query_host::action(name = "depot.program.set_bay_value_and_pallets", writes(Bay))]
pub fn set_bay_value_and_pallets(
    d: &mut Draft<'_, Depot, SetBayValueAndPallets>,
    row: EntityRef<Bay>,
    pallets: u64,
) -> Result<(), Error> {
    d.set(row, Bay::VALUE, pallets)?;
    d.set(row, Bay::PALLETS, pallets)
}

worth_program! {
    pub struct Depot;
    name: "depot.program",


    declare: [Bay, Busy, Insured, Bays, SeedBays, SetBayPallets, SetBayValueAndPallets],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Refused by its producer.
const CURSED: u64 = 13;

#[derive(Clone, Default)]
struct Script {
    runs: Arc<AtomicU64>,
    /// Charged beside the reads, over any budget a test sets when armed.
    greedy: Arc<AtomicBool>,
    /// Lets a callback try to read the operator's counters.
    leaked: Arc<OnceLock<Diagnostics>>,
    leaks: Arc<Mutex<Vec<String>>>,
}

struct World {
    home: Home<Depot>,
    session: Session<Depot>,
    script: Script,
    bay: EntityRef<Bay>,
    other: EntityRef<Bay>,
}

fn open(disk: &RamDisk, script: &Script) -> Home<Depot> {
    let told = script.clone();
    worth_query_open::HomeBuilder::<Depot>::new(RamMedia::new(disk), config())
        .bind_producer::<Busy>(move |reads, bay| {
            told.runs.fetch_add(1, Ordering::SeqCst);
            let pallets = reads.read_field(bay, Bay::PALLETS)?;
            if told.greedy.load(Ordering::SeqCst) {
                reads.with_work(|_, work| Ok(work.charge(1 << 40, ChargedBytes::ZERO)?))?;
            }
            if let Some(diagnostics) = told.leaked.get() {
                let sample = diagnostics.settlement_stats::<Busy>(None);
                told.leaks.lock().unwrap().push(format!("{sample:?}"));
            }
            match pallets {
                CURSED => Err(Unloadable::Thirteen.into()),
                pallets => Ok(pallets > 50),
            }
        })
        .bind_producer::<Insured>(|reads, bay| Ok(reads.read_field(bay, Bay::VALUE)? * 2))
        .open()
        .unwrap()
        .0
}

fn world() -> World {
    let script = Script::default();
    let home = open(&RamDisk::new(), &script);
    let session = home.session(principal(&home, "keeper", OWNER)).unwrap();
    let ((bay, other), _) = session
        .act(Run::fresh(SeedBays {}))
        .and_then(Acted::executed)
        .unwrap();
    World {
        home,
        session,
        script,
        bay,
        other,
    }
}

impl World {
    fn put(&self, bay: EntityRef<Bay>, pallets: u64) -> Result<(), Error> {
        self.session
            .act(Run::fresh(SetBayPallets {
                row: bay,
                value: pallets,
            }))
            .and_then(Acted::executed)
            .map(drop)
    }

    /// A branch whose only change is the first bay's pallets, beside a main
    /// that moved the other bay since.
    fn feature(&self, name: &str, pallets: u64) -> BranchId {
        let branches = self.session.branches();
        let feature = branches.create(name).unwrap();
        branches.switch(feature).unwrap();
        self.put(self.bay, pallets).unwrap();
        branches.switch(MAIN).unwrap();
        self.put(self.other, pallets + 1).unwrap();
        feature
    }

    fn sample(&self) -> ProducerStats {
        let diagnostics = worth_query_ops::OpsHome::new(&self.home).diagnostics();
        diagnostics
            .settlement_stats::<Busy>(Some(self.bay.id()))
            .unwrap()
    }

    /// What `run` did to the first bay, and how often its callback ran.
    fn counted<T>(&self, run: impl FnOnce() -> T) -> (T, ProducerStats, u64) {
        let (before, runs) = (self.sample(), self.script.runs.load(Ordering::SeqCst));
        let answer = run();
        let delta = self.sample().since(before).unwrap();
        (
            answer,
            delta,
            self.script.runs.load(Ordering::SeqCst) - runs,
        )
    }
}

/// `(executions, preview_executions)` and what each scope counted.
fn told(delta: ProducerStats) -> ((u64, u64), Attempts) {
    (
        (
            delta.settlement.executions,
            delta.settlement.preview_executions,
        ),
        delta.settlement.attempts,
    )
}

fn ran(executions: u64) -> AttemptStats {
    AttemptStats {
        executions,
        ..AttemptStats::default()
    }
}

#[test]
fn a_reviewed_merge_counts_a_preview_and_its_landing_only_a_replay() {
    let world = world();
    let feature = world.feature("wide", 60);
    let branches = world.session.branches();
    let (review, delta, runs) = world.counted(|| {
        branches
            .review(worth_query_host::ReviewTarget::Merge(feature))
            .unwrap()
    });
    assert_eq!(
        told(delta),
        (
            (0, 1),
            Attempts {
                merge_preview: ran(1),
                ..Attempts::default()
            }
        )
    );
    assert_eq!(runs, 1);
    drop(review);
    let head = world.session.pin().unwrap();
    assert_eq!(head.output::<Busy>(world.bay).unwrap(), Some(false));

    let (_, delta, runs) = world.counted(|| branches.merge_branch(feature, None, None).unwrap());
    let ((executions, previews), attempts) = told(delta);
    assert_eq!((executions, previews, runs), (0, 0, 0));
    assert_eq!(attempts.canonical.replays, 1, "{attempts:?}");
    let head = world.session.pin().unwrap();
    assert_eq!(head.output::<Busy>(world.bay).unwrap(), Some(true));

    let (_, delta, runs) = world.counted(|| world.put(world.bay, 70).unwrap());
    let direct = AttemptStats {
        equal_outputs: 1,
        ..ran(1)
    };
    let canonical = Attempts {
        canonical: direct,
        ..Attempts::default()
    };
    assert_eq!((told(delta), runs), (((1, 0), canonical), 1));
    assert_eq!(delta.settlement.early_cutoffs, 1);
}

#[test]
fn a_prepared_commit_counts_a_preview_and_publishing_it_nothing() {
    let world = world();
    let session = &world.session;
    let (staged, delta, runs) = world.counted(|| {
        session
            .prepare_preview(
                Run::fresh(SetBayPallets {
                    row: world.bay,
                    value: 60,
                }),
                |(), head| head.output::<Busy>(world.bay),
            )
            .and_then(PreparedPreview::settled)
            .unwrap()
    });
    let (busy, staged) = staged;
    assert_eq!((busy, runs), (Some(true), 1));
    assert_eq!(
        told(delta),
        (
            (0, 1),
            Attempts {
                commit_preview: ran(1),
                ..Attempts::default()
            }
        )
    );
    let (_, delta, runs) = world.counted(|| {
        let landed = session.publish_preview(staged);
        landed.and_then(Acted::executed).unwrap()
    });
    assert_eq!((told(delta).0, runs), ((0, 0), 0));
    let head = session.pin().unwrap();
    assert_eq!(head.output::<Busy>(world.bay).unwrap(), Some(true));
}

#[test]
fn a_gestures_frames_count_apart_and_its_adoption_runs_nothing() {
    let world = world();
    let gesture = world.session.begin_gesture().unwrap();
    for pallets in [55, 60] {
        let (_, delta, runs) = world.counted(|| {
            gesture
                .act(Run::fresh(SetBayPallets {
                    row: world.bay,
                    value: pallets,
                }))
                .and_then(Acted::executed)
                .unwrap()
        });
        let ((executions, previews), attempts) = told(delta);
        assert_eq!((executions, previews, runs), (0, 1, 1));
        assert_eq!(attempts.gesture.executions, 1);
    }
    let (_, delta, runs) = world.counted(|| gesture.adopt(Some("Fill the bay")).unwrap());
    let ((executions, previews), attempts) = told(delta);
    assert_eq!((executions, previews, runs), (0, 0, 0));
    assert_eq!(attempts.canonical.replays, 1, "{attempts:?}");
}

/// A trial copy of the world's home, and its own session as the same writer.
fn forked(world: &World) -> (Home<Depot>, Session<Depot>) {
    let elsewhere = HomeConfig::new(
        HomeId::from_bytes([81; 16]),
        clock(),
        CursorKey::new([7; 32]),
    );
    let (fork, _) = worth_query_ops::OpsHome::new(&(world.home))
        .environment_fork(RamMedia::new(&RamDisk::new()), elsewhere)
        .unwrap();
    let session = fork.session(world.session.principal()).unwrap();
    (fork, session)
}

fn sampled(home: &Home<Depot>, bay: EntityRef<Bay>) -> ProducerStats {
    let diagnostics = worth_query_ops::OpsHome::new(home).diagnostics();
    diagnostics
        .settlement_stats::<Busy>(Some(bay.id()))
        .unwrap()
}

/// Everything a viewer of main can observe.
fn transcript(world: &World, viewer: &Session<Depot>) -> String {
    let pin = viewer.pin().unwrap();
    let rows = pin.query(Bays).unwrap();
    let shown: Vec<_> = (rows.rows().iter())
        .map(|row| {
            let bay = row.id().unwrap();
            let view = pin.view(bay).unwrap();
            let insured = pin.output::<Insured>(bay);
            (view.pallets, view.value, pin.output::<Busy>(bay), insured)
        })
        .collect();
    let hidden = pin.view(world.bay).map(|view| view.value);
    let job = pin
        .compute_job(budget(1 << 20, 1 << 20), CancellationSource::new().token())
        .unwrap()
        .run(|job| Ok(job.snapshot().query(Bays)?.rows().len()));
    format!("{shown:?} {hidden:?} {job:?}")
}

mod counters;
