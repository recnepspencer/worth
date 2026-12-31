//! An assembly of solids whose report demands one child per kind of
//! dependency a confined read can leave, each on rows no other child reads.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use worth_query_host::SnapshotRead;
use worth_query_ops::PinnedSnapshotOpsExt;

use worth_query_decl::{
    lowering::Uses, worth_program, BlobField, BranchAuthorization, EntityRef, IndexProbe,
    NoRefusal, RebacPolicy, SpatialBox, WorthAction, WorthBinaryValue, WorthEntity,
    WorthManagedIndex, WorthMultikeyIndex, WorthProducer, WorthQuery, WorthQuestion, WorthRecipe,
    WorthRelation,
};
use worth_query_host::{Acted, Confined, Demanded, Draft, Error, Home, Run, Session};
use worth_query_open::{ExecutionRequestPolicy, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::JobContext;

use crate::suite::fixture::{
    answered, budget, config, principal, Drawing, TurnedDown, EDITOR, SCOPE,
};
use crate::suite::one_job::runs;

#[derive(WorthEntity)]
#[worth(name = "assembly.solid")]
pub struct Solid {
    #[worth(sensitive)]
    pub area: SpatialBox<3>,
    pub height: i64,
    pub drawing: Option<BlobField<Drawing>>,
}

#[derive(WorthRelation)]
#[worth(name = "assembly.contact", from = Solid, to = Solid, cross_context)]
pub struct Contact;

#[derive(WorthMultikeyIndex)]
#[worth(name = "assembly.area", on = Solid, spatial(area))]
pub struct Areas;

#[derive(WorthManagedIndex)]
#[worth(name = "assembly.height", on = Solid, ordered(height))]
pub struct Heights;

#[derive(WorthQuery)]
#[worth(name = "assembly.low", from = Solid, public, order_by(height), select(height), limit = 2)]
pub struct Low {
    #[worth(on = height, cmp = "<=")]
    pub ceiling: i64,
}

type Id = EntityRef<Solid>;

/// What a child measures.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "assembly.gauge")]
#[repr(u8)]
pub enum Gauge {
    /// One child of a [`Board`], over the rows it reads.
    Child(Kind, Vec<Id>) = 1,
    /// The height of a row, as the numbered child of a board's last one.
    Grandchild(u8, Id) = 2,
    Height(Id) = 3,
    Exists(Id) = 4,
    /// The height of the one solid this one touches, or zero.
    Touching(Id) = 5,
    /// Whatever the test installed under this key, or the key.
    Key(u8) = 6,
}

impl WorthQuestion for Gauge {}

/// Children a parent brings together, asked in a loop or as one batch.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "assembly.fan")]
pub struct Fan {
    pub of: Vec<Gauge>,
    pub batch: bool,
}

impl WorthQuestion for Fan {}

impl Fan {
    pub fn batch(of: impl IntoIterator<Item = Gauge>) -> Self {
        Self {
            of: of.into_iter().collect(),
            batch: true,
        }
    }

    pub fn keys(keys: impl IntoIterator<Item = u8>) -> Self {
        Self::batch(keys.into_iter().map(Gauge::Key))
    }
}

/// One child's answer.
#[derive(WorthRecipe)]
#[worth(name = "assembly.measure",  question = Gauge, output = u64, reads(Solid::AREA), outgoing(Contact), uses(Measure, Report))]
pub struct Measure;

/// Waits for a flag another worker is certain to raise.
pub fn await_raised(flag: &AtomicBool) {
    for _ in 0..6000 {
        if flag.load(Ordering::SeqCst) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no worker raised the flag");
}

/// The parent over every child.
#[derive(WorthRecipe)]
#[worth(name = "assembly.report",  question = Fan, output = u64, reads(Solid::AREA), outgoing(Contact), uses(Measure))]
pub struct Report;

/// The same parent when it may decline.
#[derive(WorthRecipe)]
#[worth(name = "assembly.audit",  question = Fan, output = u64, refusal = TurnedDown, reads(Solid::AREA), outgoing(Contact), uses(Measure))]
pub struct Audit;

#[derive(WorthAction)]
#[worth(name = "assembly.edit", writes(Solid, Contact))]
pub struct Edit {}

worth_program! {
    pub struct Assembly;
    name: "assembly",
    entities: [Solid],
    relations: [Contact],
    indexes: [Areas, Heights],
    queries: [Low],
    recipes: [Measure, Report, Audit],
    actions: [Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub fn workers(count: usize) -> ExecutionRequestPolicy {
    match count {
        0 => ExecutionRequestPolicy::Serial,
        _ => ExecutionRequestPolicy::Automatic(count.try_into().unwrap()),
    }
}

/// How often each child of a board ran: the eight children, then the two
/// grandchildren.
#[derive(Clone, Default)]
pub struct Runs(Arc<[AtomicU64; 10]>);

impl Runs {
    fn one(&self, at: usize) {
        self.0[at].fetch_add(1, Ordering::SeqCst);
    }

    /// The counts since the last call.
    pub fn take(&self) -> [u64; 10] {
        std::array::from_fn(|at| self.0[at].swap(0, Ordering::SeqCst))
    }
}

pub type Said = Result<u64, Demanded<NoRefusal>>;

/// The assembly on `disk`, with these recipes for its children and its
/// parent.
pub fn built(
    disk: &RamDisk,
    config: HomeConfig,
    measure: impl Fn(&Confined<'_, Assembly, Measure>, &Gauge) -> Said + Send + Sync + 'static,
    report: impl Fn(&Confined<'_, Assembly, Report>, &Fan) -> Said + Send + Sync + 'static,
) -> Home<Assembly> {
    audited(disk, config, measure, report, brought)
}

/// The same with a recipe for the parent that may decline.
pub fn audited(
    disk: &RamDisk,
    config: HomeConfig,
    measure: impl Fn(&Confined<'_, Assembly, Measure>, &Gauge) -> Said + Send + Sync + 'static,
    report: impl Fn(&Confined<'_, Assembly, Report>, &Fan) -> Said + Send + Sync + 'static,
    audit: impl Fn(&Confined<'_, Assembly, Audit>, &Fan) -> Result<u64, Demanded<TurnedDown>>
        + Send
        + Sync
        + 'static,
) -> Home<Assembly> {
    let home = worth_query_open::HomeBuilder::<Assembly>::new(RamMedia::new(disk), config)
        .bind_recipe::<Measure>(measure)
        .bind_recipe::<Report>(report)
        .bind_recipe::<Audit>(audit);
    home.open().unwrap().0
}

/// An editor's session on a fresh home whose requests run on `count`
/// workers, with these recipes.
pub fn rigged(
    count: usize,
    measure: impl Fn(&Confined<'_, Assembly, Measure>, &Gauge) -> Said + Send + Sync + 'static,
    report: impl Fn(&Confined<'_, Assembly, Report>, &Fan) -> Said + Send + Sync + 'static,
) -> (Home<Assembly>, Session<Assembly>) {
    let config = config().workers(workers(count));
    seated(built(&RamDisk::new(), config, measure, report))
}

fn seated(home: Home<Assembly>) -> (Home<Assembly>, Session<Assembly>) {
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    (home, session)
}

/// The assembly, counting the children of its boards in `runs`.
pub fn open(disk: &RamDisk, policy: ExecutionRequestPolicy, runs: &Runs) -> Home<Assembly> {
    let runs = runs.clone();
    let measure =
        move |c: &Confined<'_, Assembly, Measure>, gauge: &Gauge| measured(c, gauge, &runs);
    built(disk, config().workers(policy), measure, brought)
}

/// An editor's session on a fresh home whose requests run on `policy`.
pub fn assembly(policy: ExecutionRequestPolicy) -> (Home<Assembly>, Session<Assembly>) {
    seated(open(&RamDisk::new(), policy, &Runs::default()))
}

/// The same with a board on it.
pub fn boarded(policy: ExecutionRequestPolicy) -> (Home<Assembly>, Session<Assembly>, Board) {
    let runs = Runs::default();
    let (home, session) = seated(open(&RamDisk::new(), policy, &runs));
    let board = Board::new(&session, runs);
    (home, session, board)
}

pub fn edit<T>(
    s: &Session<Assembly>,
    mut f: impl FnMut(&mut Draft<'_, Assembly, Edit>) -> Result<T, Error>,
) -> T {
    s.act(Run::fresh(s.principal(), Edit {}), |draft, _| f(draft))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

/// A request on the session's head, with the workers of its home.
pub fn request<T>(
    s: &Session<Assembly>,
    f: impl FnOnce(&mut JobContext<'_, Assembly>) -> Result<T, Error>,
) -> Result<T, Error> {
    s.pin()?
        .compute_job(
            budget(1_000_000, 1 << 30),
            worth_query_ops::CancellationSource::new().token(),
        )?
        .run(f)
        .map(|(answer, _)| answer)
}

/// A solid outside the probed region and, above 4, outside the query.
pub fn solid(x: f64, height: i64) -> Solid {
    let point = [x, 0., 0.];
    Solid {
        area: SpatialBox::new(point, point).unwrap(),
        height,
        drawing: None,
    }
}

pub fn region() -> IndexProbe {
    IndexProbe::overlapping(SpatialBox::new([0.; 3], [1.; 3]).unwrap()).unwrap()
}
mod board;
pub use board::{Board, Kind, KINDS};

/// What `gauge` reads, counted in `runs` for a board's children.
pub fn measured(c: &Confined<'_, Assembly, Measure>, gauge: &Gauge, runs: &Runs) -> Said {
    let count = |n: usize| u64::try_from(n).unwrap();
    let (kind, ids) = match gauge {
        Gauge::Child(kind, ids) => (*kind, ids),
        Gauge::Grandchild(at, id) => {
            runs.one(usize::from(*at));
            return Ok(height(c, *id)?);
        }
        Gauge::Height(id) => return Ok(height(c, *id)?),
        Gauge::Exists(id) => return Ok(u64::from(c.exists(*id)?)),
        Gauge::Touching(id) => {
            return Ok(match c.neighbor_ids::<Contact>(*id, 8)?.as_slice() {
                [] => 0,
                [only] => height(c, *only)?,
                _ => panic!("unexpected edge target"),
            })
        }
        Gauge::Key(key) => return Ok(u64::from(*key)),
    };
    runs.one(KINDS.iter().position(|k| *k == kind).unwrap());
    Ok(match kind {
        Kind::Row => height(c, ids[0])?,
        Kind::AbsentRow => {
            let absent = Id::keyed(SCOPE, b"absent");
            u64::from(c.get_view(absent)?.is_some())
        }
        Kind::Edges => count(c.neighbors::<Contact>(ids[0], 8)?.steps().len()),
        Kind::EmptyRange => count(c.neighbors_in::<Contact>(ids[0], 8)?.steps().len()),
        Kind::OneEdge => count(c.neighbors::<Contact>(ids[0], 1)?.steps().len()),
        Kind::Probe => count(c.probe::<Areas>(&region())?.len()),
        Kind::Query => {
            let first = c.query(Low { ceiling: 4 })?;
            let mut seen = first.rows().len();
            if let Some(next) = first.next() {
                let page = c.query_with(
                    Low { ceiling: 4 },
                    worth_query_host::QueryOptions::After(next),
                )?;
                for row in page.rows() {
                    let last = row.value(Solid::HEIGHT)?.present().unwrap();
                    seen += usize::try_from(last).unwrap();
                }
            }
            count(seen)
        }
        Kind::Grandchildren => {
            let heights = [(8, ids[0]), (9, ids[1])].map(|(at, id)| Gauge::Grandchild(at, id));
            let heights = c.ask_each::<Measure>(&heights)?;
            let [tens, ones] = <[_; 2]>::try_from(heights).unwrap().map(answered);
            tens * 10 + ones
        }
    })
}

/// The answers of `gauges`, asked one by one or as one batch.
pub fn each<W: WorthProducer + Uses<Measure>>(
    c: &Confined<'_, Assembly, W>,
    gauges: &[Gauge],
    batch: bool,
) -> Result<Vec<u64>, Demanded<W::Refusal>> {
    let answers = match batch {
        true => c.ask_each::<Measure>(gauges)?,
        false => (gauges.iter())
            .map(|gauge| c.ask::<Measure>(gauge))
            .collect::<Result<_, _>>()?,
    };
    Ok(answers.into_iter().map(answered).collect())
}

/// Every child's answer, brought together.
pub fn brought<W: WorthProducer + Uses<Measure>>(
    c: &Confined<'_, Assembly, W>,
    fan: &Fan,
) -> Result<u64, Demanded<W::Refusal>> {
    let answers = each(c, &fan.of, fan.batch)?;
    Ok(answers.into_iter().fold(0, |sum, next| sum * 100 + next))
}

/// Every child's answer, added up.
pub fn summed(c: &Confined<'_, Assembly, Report>, fan: &Fan) -> Said {
    Ok(each(c, &fan.of, fan.batch)?.into_iter().sum())
}

pub fn height<W>(c: &Confined<'_, Assembly, W>, id: Id) -> Result<u64, Error> {
    Ok(u64::try_from(c.view(id)?.height).unwrap())
}

/// The parent's answer within `ctx`.
pub fn report(ctx: &JobContext<'_, Assembly>, fan: &Fan) -> Result<u64, Error> {
    Ok(answered(ctx.ask::<Report>(fan)?))
}

/// The same, saved with all it was given.
pub fn saved(
    home: &Home<Assembly>,
    ctx: &JobContext<'_, Assembly>,
    fan: &Fan,
) -> Result<u64, Error> {
    Ok(answered(
        worth_query_ops::OpsHome::new(home)
            .memo_writer()
            .persist_answer::<Report>(ctx, fan)?,
    ))
}

/// A job on the session's head that may spend this much.
pub fn job(s: &Session<Assembly>, units: u64) -> worth_query_ops::ManagedComputeJob<Assembly> {
    let stop = worth_query_ops::CancellationSource::new().token();
    s.pin()
        .unwrap()
        .compute_job(budget(units, 1 << 20), stop)
        .unwrap()
}

/// The board's parent on the head: how often it ran, its children's runs
/// and its answer.
pub fn observe(
    home: &Home<Assembly>,
    s: &Session<Assembly>,
    board: &Board,
    batch: bool,
) -> (u64, [u64; 10], u64) {
    let ask = || request(s, |ctx| report(ctx, &board.fan(batch))).unwrap();
    let (answer, parents) = runs::<Assembly, Report, _>(home, &s.pin().unwrap(), ask);
    (parents, board.runs(), answer)
}
