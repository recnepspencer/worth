//! An assembly of solids whose report demands one child per kind of
//! dependency a confined read can leave, each on rows no other child reads.
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::{
    worth_program, BlobField, BranchAuthorization, ColumnReader, ColumnWriter, EntityRef,
    RebacPolicy, SpatialBox, TypeFingerprint, ValueError, WorthAction, WorthBinaryValue,
    WorthManagedIndex, WorthMultikeyIndex, WorthProducer, WorthQuery, WorthRelation, WorthSchema,
};
use worth_query_host::{
    Acted, Confined, Draft, EntityId, Error, ExecutionRequestPolicy, Home, IndexProbe, JobContext,
    RamDisk, RamMedia, Reading, Run, Session, Work,
};

use crate::suite::fixture::{budget, config, principal, Drawing, TurnedDown, EDITOR, SCOPE};

#[derive(WorthSchema)]
#[worth(entity = "assembly.solid")]
pub struct Solid {
    #[worth(sensitive)]
    pub area: SpatialBox<3>,
    pub height: i64,
    pub drawing: Option<BlobField<Drawing>>,
}

#[derive(WorthSchema)]
#[worth(relation = "assembly.contact", from = Solid, to = Solid, cross_context)]
pub struct Contact;

#[derive(WorthMultikeyIndex)]
#[worth(index = "assembly.area", on = Solid, spatial(area))]
pub struct Areas;

#[derive(WorthManagedIndex)]
#[worth(index = "assembly.height", on = Solid, ordered(height))]
pub struct Heights;

#[derive(WorthQuery)]
#[worth(query = "assembly.low", from = Solid, public, order_by(height), select(height), limit = 2)]
pub struct Low {
    #[worth(on = height, cmp = "<=")]
    pub ceiling: i64,
}

/// One child's answer.
#[derive(WorthProducer)]
#[worth(producer = "assembly.measure", evaluation = fresh, output = u64, reads(Solid::AREA), outgoing(Contact))]
pub struct Measure;

/// Holds up a reader between the memo's answer and its use of it.
#[derive(Default)]
pub struct Gate {
    pub answered: AtomicBool,
    pub open: AtomicBool,
}

thread_local! {
    pub static DECODES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The gate the next [`Handed`] this thread decodes waits at.
    pub static GATE: RefCell<Option<Arc<Gate>>> = const { RefCell::new(None) };
}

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

/// An answer a reader decodes at its [`GATE`]. Only a memo's answer is
/// decoded, never the one its own callback gave.
pub struct Handed(pub u64);

impl WorthBinaryValue for Handed {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("assembly.handed", 1);
    const MIN_WIRE_BYTES: usize = 8;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        out.write(&self.0)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        DECODES.set(DECODES.get() + 1);
        if let Some(gate) = GATE.take() {
            gate.answered.store(true, Ordering::SeqCst);
            await_raised(&gate.open);
        }
        input.read().map(Handed)
    }
}

#[derive(WorthProducer)]
#[worth(producer = "assembly.handoff", evaluation = fresh, output = Handed, reads(Solid::AREA), outgoing(Contact))]
pub struct Handoff;

/// The parent over every child.
#[derive(WorthProducer)]
#[worth(producer = "assembly.report", evaluation = fresh, output = u64, reads(Solid::AREA), outgoing(Contact))]
pub struct Report;

/// The same parent when it may decline.
#[derive(WorthProducer)]
#[worth(producer = "assembly.audit", evaluation = fresh, output = u64, refusal = TurnedDown, reads(Solid::AREA), outgoing(Contact))]
pub struct Audit;

#[derive(WorthAction)]
#[worth(action = "assembly.edit", writes(Solid, Contact))]
pub struct Edit {}

worth_program! {
    pub struct Assembly;
    name: "assembly",
    entities: [Solid],
    relations: [Contact],
    indexes: [Areas, Heights],
    queries: [Low],
    producers: [Measure, Handoff, Report, Audit],
    actions: [Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub fn workers(count: usize) -> ExecutionRequestPolicy {
    match count {
        0 => ExecutionRequestPolicy::Serial,
        _ => ExecutionRequestPolicy::Automatic(count.try_into().unwrap()),
    }
}

pub fn open(disk: &RamDisk, policy: ExecutionRequestPolicy) -> Home<Assembly> {
    let config = config().workers(policy);
    Home::open(RamMedia::new(disk), config).unwrap().0
}

/// An editor's session on a fresh home whose requests run on `policy`.
pub fn assembly(policy: ExecutionRequestPolicy) -> (Home<Assembly>, Session<Assembly>) {
    let home = open(&RamDisk::new(), policy);
    let editor = principal(&home, "editor", EDITOR);
    let session = home.session(editor).unwrap();
    (home, session)
}

pub fn edit<T>(
    s: &Session<Assembly>,
    f: impl FnMut(&mut Draft<'_, Assembly, Edit>) -> Result<T, Error>,
) -> T {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, f)
        .and_then(Acted::executed)
        .unwrap()
        .0
}

/// A request on the session's head, with the workers of its home.
pub fn request<T>(
    s: &Session<Assembly>,
    f: impl FnOnce(&mut JobContext<'_, Assembly>) -> Result<T, Error>,
) -> Result<T, Error> {
    s.compute_job(
        budget(1_000_000, 1 << 30),
        worth_query_host::CancellationSource::new().token(),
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

/// How a child depends on the assembly.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Row,
    AbsentRow,
    Edges,
    EmptyRange,
    RelationOwner,
    Probe,
    Query,
    Grandchildren,
}

pub const KINDS: [Kind; 8] = [
    Kind::Row,
    Kind::AbsentRow,
    Kind::Edges,
    Kind::EmptyRange,
    Kind::RelationOwner,
    Kind::Probe,
    Kind::Query,
    Kind::Grandchildren,
];

pub struct Demand {
    pub at: usize,
    pub kind: Kind,
    key: [u8; 1],
    rows: Vec<EntityId>,
}

/// The rows each kind of child reads, and how often each child ran.
pub struct Board {
    pub ids: Vec<EntityRef<Solid>>,
    pub demands: Vec<Demand>,
    runs: [AtomicU64; 10],
}

impl Board {
    pub fn new(s: &Session<Assembly>) -> Self {
        let ids = edit(s, |d| {
            let mut ids = Vec::new();
            for (x, height) in [
                (50., 9), // 0: a named row
                (50., 9), // 1: an owner with one edge
                (50., 9), // 2: an owner without any
                (50., 9), // 3: a declared relation owner
                (0., 9),  // 4: inside the probed region
                (50., 1), // 5..8: three matches over two pages
                (50., 2),
                (50., 3),
                (50., 6), // 8, 9: the grandchildren's rows
                (50., 7),
                (50., 9), // 10, 11: read by no one
                (50., 9),
            ] {
                ids.push(d.insert(solid(x, height))?);
            }
            d.relate::<Contact>(ids[1], ids[10])?;
            Ok(ids)
        });
        let rows = |kind| match kind {
            Kind::Row => vec![ids[0].id()],
            Kind::RelationOwner => vec![ids[3].id()],
            Kind::AbsentRow
            | Kind::Edges
            | Kind::EmptyRange
            | Kind::Probe
            | Kind::Query
            | Kind::Grandchildren => Vec::new(),
        };
        let demands = (KINDS.into_iter().enumerate())
            .map(|(at, kind)| Demand {
                at,
                kind,
                key: [u8::try_from(at).unwrap()],
                rows: rows(kind),
            })
            .collect();
        Self {
            ids,
            demands,
            runs: Default::default(),
        }
    }

    /// The run counts since the last call: the eight children, then the two
    /// grandchildren.
    pub fn runs(&self) -> [u64; 10] {
        std::array::from_fn(|at| self.runs[at].swap(0, Ordering::SeqCst))
    }

    /// Changes exactly what a child of `kind` rests on.
    pub fn touch(&self, s: &Session<Assembly>, kind: Kind) {
        edit(s, |d| self.touch_in(d, kind));
    }

    pub fn touch_in(&self, d: &mut Draft<'_, Assembly, Edit>, kind: Kind) -> Result<(), Error> {
        let ids = &self.ids;
        match kind {
            Kind::Row => d.set(ids[0], Solid::HEIGHT, 8),
            Kind::AbsentRow => d.insert_keyed(b"absent", solid(50., 9)).map(drop),
            Kind::Edges => d.relate::<Contact>(ids[1], ids[11]),
            Kind::EmptyRange => d.relate::<Contact>(ids[10], ids[2]),
            Kind::RelationOwner => d.relate::<Contact>(ids[3], ids[10]),
            Kind::Probe => d.set(ids[4], Solid::AREA, solid(50., 9).area),
            Kind::Query => d.set(ids[7], Solid::HEIGHT, 4),
            Kind::Grandchildren => d.set(ids[9], Solid::HEIGHT, 8),
        }
    }

    pub fn child(&self, c: &Confined<'_, Assembly>, work: &Work, d: &Demand) -> Result<u64, Error> {
        self.runs[d.at].fetch_add(1, Ordering::SeqCst);
        let ids = &self.ids;
        let count = |n: usize| u64::try_from(n).unwrap();
        match d.kind {
            Kind::Row => height(c, ids[0]),
            Kind::AbsentRow => {
                let absent = EntityRef::<Solid>::keyed(SCOPE, b"absent");
                Ok(u64::from(c.row_dynamic(absent)?.is_some()))
            }
            Kind::Edges => Ok(count(c.neighbors_dynamic::<Contact>(ids[1], 8)?.len())),
            Kind::EmptyRange => Ok(count(c.neighbors_in_dynamic::<Contact>(ids[2], 8)?.len())),
            Kind::RelationOwner => Ok(count(c.neighbors::<Contact>(ids[3], 8)?.len())),
            Kind::Probe => Ok(count(c.probe::<Areas>(&region())?.len())),
            Kind::Query => {
                let first = c.query(Low { ceiling: 4 })?;
                let mut seen = first.rows().len();
                if let Some(next) = first.next() {
                    let page = c.query_after(Low { ceiling: 4 }, next)?;
                    for row in page.rows() {
                        let last = row.value(Solid::HEIGHT)?.present().unwrap();
                        seen += usize::try_from(last).unwrap();
                    }
                }
                Ok(count(seen))
            }
            Kind::Grandchildren => {
                let heights = c.produce_ordered::<Measure, _>(
                    work,
                    &[(8, [ids[8].id()]), (9, [ids[9].id()])],
                    |(_, rows)| Reading::for_rows(b"grandchild", rows),
                    |c, _, &(at, _)| {
                        self.runs[at].fetch_add(1, Ordering::SeqCst);
                        Ok(height(c, ids[at])?)
                    },
                )?;
                Ok(heights[0] * 10 + heights[1])
            }
        }
    }

    /// Every child's answer, demanded one by one or as one batch.
    pub fn fan(&self, c: &Confined<'_, Assembly>, by: By<'_>) -> Result<u64, Error> {
        let answers = match by {
            By::Loop(work) => (self.demands.iter())
                .map(|d| c.produce::<Measure>(d.reading(), |c, _| Ok(self.child(c, work, d)?)))
                .collect::<Result<Vec<_>, _>>()?,
            By::Batch(work) => c.produce_ordered::<Measure, _>(
                work,
                &self.demands,
                Demand::reading,
                |c, work, d| Ok(self.child(c, work, d)?),
            )?,
        };
        Ok(answers.into_iter().fold(0, |sum, next| sum * 100 + next))
    }
}

/// How a parent demands its children.
#[derive(Clone, Copy)]
pub enum By<'w> {
    Loop(&'w Work),
    Batch(&'w Work),
}

impl Demand {
    pub fn reading(&self) -> Reading<'_> {
        let named = Reading::for_rows(&self.key, &self.rows);
        match self.kind {
            Kind::Row => named,
            Kind::RelationOwner => {
                Reading::for_relation_owners(Contact::RELATION, &self.rows).inputs(&self.key)
            }
            Kind::Probe | Kind::Query => named.with_queries(),
            Kind::AbsentRow | Kind::Edges | Kind::EmptyRange | Kind::Grandchildren => {
                named.with_dynamic_reads()
            }
        }
    }
}

pub fn height(c: &Confined<'_, Assembly>, id: EntityRef<Solid>) -> Result<u64, Error> {
    Ok(u64::try_from(c.view(id)?.height).unwrap())
}

/// The parent's own reading, which names nothing of its own.
pub fn report() -> Reading<'static> {
    Reading::for_rows(b"report", &[])
}
