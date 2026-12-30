//! Two parts are driven from one settings row. Each part's projection reads
//! the whole row and picks the setting that drives it, so an edit to one
//! setting runs both projections and changes the answer of only one. What
//! reads the other projection has nothing to do, on a commit, in a preview
//! and in a merge.
use super::fixture::{config, principal, OWNER, SCOPE};
use crate::suite::fixture::Ordinal;
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthProducer,
    WorthQuery, WorthSchema,
};
use worth_query_host::{
    Acted, BranchId, CommitId, Error, ExecutionRequestPolicy, Home, RamDisk, RamMedia, Run,
    ScopeKey, Session, SnapshotRead, MAIN,
};

mod merge_steps;

#[derive(WorthSchema)]
#[worth(entity = "drive.machine")]
pub struct Machine {
    pub number: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "drive.settings", disclosed_with = Machine)]
pub struct Settings {
    pub machine: EntityRef<Machine>,
    pub width: u64,
    pub travel: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "drive.feature", disclosed_with = Machine)]
pub struct Feature {
    pub machine: EntityRef<Machine>,
    pub position: u64,
    #[worth(weak_ref = "settings outlive every part")]
    pub settings: EntityRef<Settings>,
    pub follows_travel: bool,
}

/// The dimension a projection picked, as a row of its own.
#[derive(WorthSchema)]
#[worth(entity = "drive.dimension", disclosed_with = Machine, via=machine, local_key=Ordinal)]
pub struct Dimension {
    pub machine: EntityRef<Machine>,
    pub value: u64,
}

#[derive(WorthProducer)]
#[worth(producer = "drive.project", subject = Feature, output = u64, emits(Dimension), rank = Feature::POSITION, owner = Feature::MACHINE, reads(Feature::{FOLLOWS_TRAVEL, SETTINGS}, Settings::{TRAVEL, WIDTH}))]
pub struct Project;

#[derive(WorthProducer)]
#[worth(producer = "drive.shape", subject = Feature, output = u64, rank = Feature::POSITION, owner = Feature::MACHINE, uses(Project), reads(Feature::{FOLLOWS_TRAVEL, SETTINGS}))]
pub struct Shape;

#[derive(WorthProducer)]
#[worth(producer = "drive.annotate", subject = Dimension, output = u64, reads(Dimension::VALUE))]
pub struct Annotate;

#[derive(WorthAction)]
#[worth(action = "drive.edit", writes(Machine, Settings, Feature))]
pub struct Edit {}

#[derive(WorthQuery)]
#[worth(query = "drive.dimensions", from = Dimension, public, order_by(value))]
pub struct Dimensions;

worth_program! {
    pub struct Drives;
    name: "drive.core",
    entities: [Machine, Settings, Feature, Dimension],
    actions: [Edit],
    producers: [Project, Shape, Annotate],
    queries: [Dimensions],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Every producer callback that ran, by name and by the value it read.
#[derive(Clone, Default)]
struct Ran(Arc<Mutex<Vec<(&'static str, u64)>>>);

impl Ran {
    fn note(&self, name: &'static str, value: u64) {
        self.0.lock().unwrap().push((name, value));
    }

    fn take(&self) -> Vec<(&'static str, u64)> {
        let mut ran = std::mem::take(&mut *self.0.lock().unwrap());
        ran.sort_unstable();
        ran
    }
}

fn open(disk: &RamDisk, workers: usize, ran: &Ran) -> Home<Drives> {
    let (project, shape, annotate) = (ran.clone(), ran.clone(), ran.clone());
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    Home::<Drives>::builder(RamMedia::new(disk), config().workers(policy))
        .footprint(Feature::POSITION, |rank| {
            worth_query_decl::Footprint::Keys(vec![rank])
        })
        .produce_rows::<Project, Feature>(move |r, id, rows| {
            let settings = r.field(id, Feature::SETTINGS)?;
            let (width, travel) = (
                r.field(settings, Settings::WIDTH)?,
                r.field(settings, Settings::TRAVEL)?,
            );
            let value = if r.field(id, Feature::FOLLOWS_TRAVEL)? {
                travel
            } else {
                width
            };
            project.note("project", value);

            rows.put(Ordinal(0), NewDimension { value })?;
            Ok(value)
        })
        .produce::<Shape, Feature>(move |r, id| {
            let value = r.produced::<Project, _>(id)?.unwrap_or_default();
            shape.note("shape", value);
            Ok(value * 2)
        })
        .produce::<Annotate, Dimension>(move |r, id| {
            let value = r.field(id, Dimension::VALUE)?;
            annotate.note("annotate", value);
            Ok(value + 1)
        })
        .open()
        .unwrap()
        .0
}

/// One machine's settings and the two parts driven from them: the first
/// from the width, the second from the travel.
#[derive(Clone, Copy)]
struct Rig {
    settings: EntityRef<Settings>,
    features: [EntityRef<Feature>; 2],
}

struct World {
    disk: RamDisk,
    home: Home<Drives>,
    s: Session<Drives>,
    rig: Rig,
    ran: Ran,
}

const WIDTH: u64 = 6;
const TRAVEL: u64 = 100;
/// The workers settling, and which part is ranked first.
const WAYS: [(usize, u64); 4] = [(1, 0), (1, 1), (4, 0), (4, 1)];

/// A machine in `scope` whose width-driven part has rank `idler`.
fn rig(s: &Session<Drives>, scope: ScopeKey, idler: u64) -> Rig {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
        let d = d.in_scope(scope);
        let machine = d.insert(Machine { number: 1 })?;
        let settings = d.insert(Settings {
            machine,
            width: WIDTH,
            travel: TRAVEL,
        })?;
        let mut feature = |position, follows_travel| {
            d.insert(Feature {
                machine,
                position,
                settings,
                follows_travel,
            })
        };
        let features = [feature(idler, false)?, feature(1 - idler, true)?];
        Ok(Rig { settings, features })
    })
    .and_then(Acted::executed)
    .unwrap()
    .0
}

/// Commits both settings of `rig` on `branch`, if they change it, and
/// returns to main.
fn set(
    s: &Session<Drives>,
    branch: BranchId,
    rig: Rig,
    width: u64,
    travel: u64,
) -> Option<CommitId> {
    s.branches().switch(branch).unwrap();
    let (_, receipt) = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
            d.set(rig.settings, Settings::WIDTH, width)?;
            d.set(rig.settings, Settings::TRAVEL, travel)
        })
        .and_then(Acted::executed)
        .unwrap();
    s.branches().switch(MAIN).unwrap();
    receipt.commit()
}

fn shapes<S: SnapshotRead<Drives>>(head: &S, rig: Rig) -> Result<[Option<u64>; 2], Error> {
    let [idler, driven] = rig.features;
    Ok([
        head.produced::<Shape, _>(idler)?,
        head.produced::<Shape, _>(driven)?,
    ])
}

/// What a change of the travel alone runs: both projections read the row it
/// is in, and only the part whose projection changed goes on.
fn driven_by(travel: u64) -> [(&'static str, u64); 4] {
    [
        ("annotate", travel),
        ("project", WIDTH),
        ("project", travel),
        ("shape", travel),
    ]
}

impl World {
    fn new(workers: usize, idler: u64) -> Self {
        let (disk, ran) = (RamDisk::new(), Ran::default());
        let home = open(&disk, workers, &ran);
        let s = home.session(principal(&home, "maker", OWNER)).unwrap();
        let rig = rig(&s, SCOPE, idler);
        ran.take();
        Self {
            disk,
            home,
            s,
            rig,
            ran,
        }
    }

    fn set(&self, branch: BranchId, width: u64, travel: u64) -> Option<CommitId> {
        set(&self.s, branch, self.rig, width, travel)
    }

    /// A branch that moved the travel to `travel` while main moved on in a
    /// machine of its own, so merging it needs a merge commit.
    fn diverged(&self, travel: u64) -> BranchId {
        let work = self.s.branches().create("work").unwrap();
        self.set(work, WIDTH, travel);
        rig(&self.s, SCOPE, 0);
        self.ran.take();
        work
    }

    fn shapes(&self) -> [Option<u64>; 2] {
        shapes(&self.s.pin().unwrap(), self.rig).unwrap()
    }

    /// Closes the home and opens its disk again with no producer having run.
    fn reopen(self) -> Self {
        let Self {
            disk,
            home,
            s,
            rig,
            ran,
        } = self;
        let who = s.principal();
        drop((s, home));
        let home = open(&disk, 1, &ran);
        let s = home.session(who).unwrap();
        Self {
            disk,
            home,
            s,
            rig,
            ran,
        }
    }
}

#[test]
fn a_commit_runs_only_the_readers_of_the_projection_that_changed() {
    for (workers, idler) in WAYS {
        let at = format!("{workers} workers, idler {idler}");
        let w = World::new(workers, idler);
        w.set(MAIN, WIDTH, 200);
        assert_eq!(w.ran.take(), driven_by(200), "{at}");
        assert_eq!(w.shapes(), [Some(2 * WIDTH), Some(400)]);
        // Both changed, so both readers run.
        w.set(MAIN, 7, 300);
        let both = ["annotate", "project", "shape"].map(|name| [(name, 7), (name, 300)]);
        assert_eq!(w.ran.take(), both.concat(), "{at}");
        assert_eq!(w.shapes(), [Some(14), Some(600)]);

        let w = w.reopen();
        assert_eq!(w.shapes(), [Some(14), Some(600)]);
        assert_eq!(w.ran.take(), [], "a cold open settles nothing: {at}");
        w.set(MAIN, 7, 400);
        let expected = [
            ("annotate", 400),
            ("project", 7),
            ("project", 400),
            ("shape", 400),
        ];
        assert_eq!(w.ran.take(), expected, "the first edit after it: {at}");
        assert_eq!(w.shapes(), [Some(14), Some(800)]);
    }
}
