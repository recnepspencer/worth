//! What an operator's counters say settlements did, by what each settled
//! for. A preview counts apart from commits, landing what it worked out
//! counts no callback at all, and counters of different things never
//! subtract. A reader's own surfaces show none of it.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, ProducerRefusal, RebacPolicy, WorthAction,
    WorthProducer, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Acted, AttemptStats, Attempts, BranchId, CancellationSource, ChargedBytes, CursorKey,
    Diagnostics, Error, Home, HomeConfig, HomeId, PreparedPreview, ProducerDefect, ProducerStats,
    RamDisk, RamMedia, Run, Session, SnapshotRead, MAIN,
};

use super::fixture::{budget, clock, config, principal, OWNER, VIEWER};

#[derive(WorthSchema)]
#[worth(entity = "depot.bay")]
pub struct Bay {
    pub pallets: u64,
    #[worth(sensitive)]
    pub value: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "depot.unloadable")]
pub enum Unloadable {
    #[worth(say = "nobody loads thirteen")]
    Thirteen,
}

/// Whether a bay is over half full: seldom changes when its pallets do.
#[derive(WorthProducer)]
#[worth(producer = "depot.busy", subject = Bay, output = bool, refusal = Unloadable, reads(Bay::PALLETS))]
pub struct Busy;

/// Reads a field that only an editor may see.
#[derive(WorthProducer)]
#[worth(producer = "depot.insured", subject = Bay, output = u64, reads(Bay::VALUE))]
pub struct Insured;

#[derive(WorthQuery)]
#[worth(query = "depot.bays", from = Bay, public, order_by(pallets))]
pub struct Bays;

#[derive(WorthAction)]
#[worth(action = "depot.move", writes(Bay))]
pub struct Move {}

worth_program! {
    pub struct Depot;
    name: "depot.program",
    entities: [Bay], queries: [Bays], actions: [Move], producers: [Busy, Insured],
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
    Home::<Depot>::builder(RamMedia::new(disk), config())
        .produce::<Busy>(move |reads, bay| {
            told.runs.fetch_add(1, Ordering::SeqCst);
            let pallets = reads.field(bay, Bay::PALLETS)?;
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
        .produce::<Insured>(|reads, bay| Ok(reads.field(bay, Bay::VALUE)? * 2))
        .open()
        .unwrap()
        .0
}

fn world() -> World {
    let script = Script::default();
    let home = open(&RamDisk::new(), &script);
    let session = home.session(principal(&home, "keeper", OWNER)).unwrap();
    let ((bay, other), _) = act(&session, |d| {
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
    })
    .unwrap();
    World {
        home,
        session,
        script,
        bay,
        other,
    }
}

type Draft<'a> = worth_query_host::Draft<'a, Depot, Move>;

fn act<T>(
    session: &Session<Depot>,
    write: impl FnMut(&mut Draft<'_>) -> Result<T, Error>,
) -> Result<(T, worth_query_host::Committed), Error> {
    session
        .act::<Move, _>(Run::Fresh, session.principal(), None, write)
        .and_then(Acted::executed)
}

impl World {
    fn put(&self, bay: EntityRef<Bay>, pallets: u64) -> Result<(), Error> {
        act(&self.session, |d| d.set(bay, Bay::PALLETS, pallets)).map(drop)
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
        let diagnostics = self.home.diagnostics();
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
    let (review, delta, runs) = world.counted(|| branches.review(feature).unwrap());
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
    assert_eq!(head.produced::<Busy>(world.bay).unwrap(), Some(false));

    let (_, delta, runs) = world.counted(|| branches.merge_branch(feature, None, None).unwrap());
    let ((executions, previews), attempts) = told(delta);
    assert_eq!((executions, previews, runs), (0, 0, 0));
    assert_eq!(attempts.canonical.replays, 1, "{attempts:?}");
    let head = world.session.pin().unwrap();
    assert_eq!(head.produced::<Busy>(world.bay).unwrap(), Some(true));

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
            .prepare_preview::<Move, _, _>(
                Run::Fresh,
                session.principal(),
                None,
                |d| d.set(world.bay, Bay::PALLETS, 60),
                |(), head| head.produced::<Busy>(world.bay),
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
    assert_eq!(head.produced::<Busy>(world.bay).unwrap(), Some(true));
}

#[test]
fn a_gestures_frames_count_apart_and_its_adoption_runs_nothing() {
    let world = world();
    let gesture = world.session.begin_gesture().unwrap();
    let who = world.session.principal();
    for pallets in [55, 60] {
        let (_, delta, runs) = world.counted(|| {
            gesture
                .act::<Move, _>(Run::Fresh, who, None, |d| {
                    d.set(world.bay, Bay::PALLETS, pallets)
                })
                .and_then(Acted::executed)
                .unwrap()
        });
        let ((executions, previews), attempts) = told(delta);
        assert_eq!((executions, previews, runs), (0, 1, 1));
        assert_eq!(attempts.gesture.executions, 1);
    }
    let (_, delta, runs) = world.counted(|| gesture.adopt_with_summary("Fill the bay").unwrap());
    let ((executions, previews), attempts) = told(delta);
    assert_eq!((executions, previews, runs), (0, 0, 0));
    assert_eq!(attempts.canonical.replays, 1, "{attempts:?}");
}

#[test]
fn refused_and_stopped_attempts_say_how_each_callback_ended() {
    let world = world();
    let (refused, delta, _) = world.counted(|| world.put(world.bay, CURSED));
    assert!(refused.unwrap_err().interruption().is_none());
    assert_eq!(
        delta.settlement.attempts.canonical,
        AttemptStats {
            declined: 1,
            discarded: 1,
            ..ran(1)
        }
    );
    world.script.greedy.store(true, Ordering::SeqCst);
    let (stopped, delta, _) = world.counted(|| {
        act(&world.session, |d| {
            d.limit_settlement(budget(1 << 20, 1), CancellationSource::new().token());
            d.set(world.bay, Bay::PALLETS, 60)
        })
        .map(drop)
    });
    assert!(stopped.unwrap_err().interruption().is_some());
    assert_eq!(
        (told(delta).0, delta.settlement.attempts.canonical),
        (
            (0, 0),
            AttemptStats {
                stopped: 1,
                ..AttemptStats::default()
            }
        )
    );
}

#[test]
fn samples_of_different_counters_never_subtract() {
    let disk = RamDisk::new();
    let script = Script::default();
    let world = world();
    let before = world.sample();
    world.put(world.bay, 60).unwrap();
    let after = world.sample();
    assert_eq!(after.since(before).unwrap().settlement.executions, 1);
    assert!(
        before.since(after).is_err(),
        "the later sample is not earlier"
    );

    let diagnostics = world.home.diagnostics();
    let all = diagnostics.settlement_stats::<Busy>(None).unwrap();
    let insured = diagnostics.settlement_stats::<Insured>(None).unwrap();
    assert!(all.since(before).is_err(), "another selection");
    assert!(insured.since(all).is_err(), "another producer");

    world.home.reset_producer_stats().unwrap();
    let fresh = world.sample();
    assert!(fresh.since(before).is_err(), "counters were reset");
    assert!(after.since(fresh).is_err(), "counters were reset");
    assert_eq!(world.sample().since(fresh).unwrap(), Default::default());

    // The same directory opened twice, and another home, count apart even
    // when every count agrees.
    let one = open(&disk, &script);
    let sample = |home: &Home<Depot>| {
        let diagnostics = home.diagnostics();
        diagnostics.settlement_stats::<Busy>(None).unwrap()
    };
    let first = sample(&one);
    drop(one);
    let again = sample(&open(&disk, &script));
    let elsewhere = sample(&open(&RamDisk::new(), &script));
    assert_eq!((first, first), (again, elsewhere));
    assert!(again.since(first).is_err(), "another open of one directory");
    assert!(elsewhere.since(again).is_err(), "another home");
}

/// A trial copy of the world's home, and its own session as the same writer.
fn forked(world: &World) -> (Home<Depot>, Session<Depot>) {
    let elsewhere = HomeConfig::new(
        HomeId::from_bytes([81; 16]),
        clock(),
        CursorKey::new([7; 32]),
    );
    let (fork, _) = (world.home)
        .environment_fork(RamMedia::new(&RamDisk::new()), elsewhere)
        .unwrap();
    let session = fork.session(world.session.principal()).unwrap();
    (fork, session)
}

fn sampled(home: &Home<Depot>, bay: EntityRef<Bay>) -> ProducerStats {
    let diagnostics = home.diagnostics();
    diagnostics
        .settlement_stats::<Busy>(Some(bay.id()))
        .unwrap()
}

#[test]
fn a_home_and_its_environment_fork_count_only_their_own_commits() {
    let world = world();
    let home = world.sample();
    let (fork, session) = forked(&world);
    let trial = sampled(&fork, world.bay);

    act(&session, |d| d.set(world.bay, Bay::PALLETS, 60)).unwrap();
    let ran_in_fork = sampled(&fork, world.bay).since(trial).unwrap();
    assert_eq!(told(ran_in_fork).0, (1, 0));
    let unmoved = world.sample().since(home).unwrap();
    assert_eq!(unmoved, ProducerStats::default(), "the trial's commit");

    let trial = sampled(&fork, world.bay);
    world.put(world.bay, 70).unwrap();
    assert_eq!(told(world.sample().since(home).unwrap()).0, (1, 0));
    let unmoved = sampled(&fork, world.bay).since(trial).unwrap();
    assert_eq!(unmoved, ProducerStats::default(), "the home's commit");
}

#[test]
fn resetting_a_home_or_its_environment_fork_leaves_the_other_counting() {
    let world = world();
    let home = world.sample();
    let (fork, session) = forked(&world);
    let trial = sampled(&fork, world.bay);

    fork.reset_producer_stats().unwrap();
    world.put(world.bay, 60).unwrap();
    assert_eq!(world.sample().since(home).unwrap().settlement.executions, 1);
    assert!(sampled(&fork, world.bay).since(trial).is_err());

    let trial = sampled(&fork, world.bay);
    world.home.reset_producer_stats().unwrap();
    act(&session, |d| d.set(world.bay, Bay::PALLETS, 60)).unwrap();
    let counted = sampled(&fork, world.bay).since(trial).unwrap();
    assert_eq!(counted.settlement.executions, 1);
    assert!(world.sample().since(home).is_err());
}

#[test]
fn samples_of_a_home_and_its_environment_fork_never_subtract() {
    let world = world();
    let home = world.sample();
    let (fork, _) = forked(&world);
    let trial = sampled(&fork, world.bay);
    assert_eq!(trial, home, "nothing counted yet in either");
    assert!(trial.since(home).is_err());
    assert!(home.since(trial).is_err());
}

/// A callback that got hold of the operator's counters is refused them, and
/// refused itself even if it carries on.
#[test]
fn a_producer_cannot_read_the_counters() {
    let world = world();
    assert!(world.script.leaked.set(world.home.diagnostics()).is_ok());
    let refused = world.put(world.bay, 60).unwrap_err();
    let leaks = std::mem::take(&mut *world.script.leaks.lock().unwrap());
    assert!(!leaks.is_empty());
    for leak in leaks {
        assert!(leak.contains("UnconfinedRead"), "{leak}");
    }
    assert!(
        matches!(
            refused,
            Error::ProducerDefect {
                producer: "depot.busy",
                defect: ProducerDefect::Undeclared,
                ..
            }
        ),
        "{refused:?}"
    );
    let head = world.session.pin().unwrap();
    assert_eq!(head.view(world.bay).unwrap().pallets, 1);
}

/// Everything a viewer of main can observe.
fn transcript(world: &World, viewer: &Session<Depot>) -> String {
    let pin = viewer.pin().unwrap();
    let rows = pin.query(Bays).unwrap();
    let shown: Vec<_> = (rows.rows().iter())
        .map(|row| {
            let bay = row.id().unwrap();
            let view = pin.view(bay).unwrap();
            let insured = pin.produced::<Insured>(bay);
            (view.pallets, view.value, pin.produced::<Busy>(bay), insured)
        })
        .collect();
    let hidden = pin.view(world.bay).map(|view| view.value);
    let job = pin
        .compute_job(budget(1 << 20, 1 << 20), CancellationSource::new().token())
        .unwrap()
        .run(|job| Ok(job.snapshot().query(Bays)?.rows().len()));
    format!("{shown:?} {hidden:?} {job:?}")
}

/// Twin homes differ only in what an operator counts and what others
/// previewed, dragged or had stopped. A viewer sees one and the same thing.
#[test]
fn a_viewer_sees_no_trace_of_counted_previews() {
    let twins = [world(), world()];
    let viewers = twins.each_ref().map(|world| {
        let viewer = principal(&world.home, "viewer", VIEWER);
        world.home.session(viewer).unwrap()
    });
    let feeds = viewers.each_ref().map(|viewer| {
        let mut feed = viewer.changes().unwrap();
        let _opening = feed.poll().unwrap();
        feed
    });
    let busy = &twins[0];
    busy.sample();
    busy.home
        .diagnostics()
        .settlement_stats::<Insured>(None)
        .unwrap();
    let who = busy.session.principal();
    for pallets in [60, 70, CURSED] {
        let _refused = busy.session.preview_act::<Move, _, _>(
            who,
            None,
            |d| {
                d.set(busy.bay, Bay::VALUE, pallets)?;
                d.set(busy.bay, Bay::PALLETS, pallets)
            },
            |(), head| head.produced::<Insured>(busy.bay),
        );
    }
    busy.script.greedy.store(true, Ordering::SeqCst);
    let stopped = busy.session.preview_act::<Move, _, _>(
        who,
        None,
        |d| {
            d.limit_settlement(budget(1 << 20, 1), CancellationSource::new().token());
            d.set(busy.bay, Bay::PALLETS, 80)
        },
        |(), _| Ok(()),
    );
    assert!(stopped.unwrap_err().interruption().is_some());
    busy.script.greedy.store(false, Ordering::SeqCst);
    assert!(busy.sample().settlement.preview_executions >= 3);

    let seen = |at: usize| transcript(&twins[at], &viewers[at]);
    assert_eq!(seen(0), seen(1));
    let polled = feeds.map(|mut feed| format!("{:?}", feed.poll().unwrap()));
    assert_eq!(polled[0], polled[1]);
    for world in &twins {
        world.put(world.other, 90).unwrap();
    }
    assert_eq!(seen(0), seen(1));
}
