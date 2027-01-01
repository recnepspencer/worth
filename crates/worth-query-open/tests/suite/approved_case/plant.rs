//! The action input names the answers. Every home installs the same producer.
use super::super::fixture::{config_at, text, TextKey, SCOPE};
use std::{
    num::NonZeroU8,
    sync::{Arc, Mutex},
};
use worth_query_decl::lowering::{AnswerRef, FoldLaw, Reduced};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, EvidenceRef, ExactSum, QuorumExpr,
    RebacPolicy, Timestamp, WorthBinaryValue, WorthEntity, WorthFold,
};
use worth_query_host::SnapshotRead;
use worth_query_host::{Draft, Error, Home, Session};
use worth_query_open::{ManualClock, RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "release.part")]
pub struct Part {
    pub(super) diameter: u64,
    pub(super) margin: u64,
    pub(super) color: u64,
    pub(super) analysis: u64,
    pub(super) released: bool,
    pub(super) private: u64,
    pub(super) expires: Timestamp,
    #[worth(valid_until)]
    until: Option<Timestamp>,
}

#[derive(WorthEntity)]
#[worth(name = "release.case", version = 3)]
pub struct Basis {
    analysis: Option<AnswerRef<Finding>>,
    links: Option<AnswerRef<Connections>>,
    limit: Option<AnswerRef<Finding>>,
    diameter: u64,
    acceptable: bool,
    #[worth(sensitive)]
    private: u64,
    #[worth(valid_until)]
    expires: Timestamp,
}

#[derive(Clone, Default)]
pub struct PlantHooks {
    pub(super) on_release: Arc<Mutex<Option<Box<dyn FnMut() -> Result<(), Error> + Send>>>>,
    pub(super) set_analysis_on_release: Arc<Mutex<Option<u64>>>,
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "release.edit_op")]
#[repr(u8)]
pub enum PlantOp {
    InsertPart { until_micros: Option<i64> } = 1,
    SetColor { row: Row, color: u64 } = 2,
    SetMargin { row: Row, margin: u64 } = 3,
    SetPrivate { row: Row, private: u64 } = 4,
    SetDiameter { row: Row, diameter: u64 } = 5,
    SetAnalysis { row: Row, analysis: u64 } = 6,
    DeletePart { row: Row } = 7,
    MovePartScope { row: Row, scope: u64 } = 8,
    FoundFirst = 9,
    RequestFinding { row: Row } = 10,
    RequestConnections { row: Row } = 11,
}

pub type PlantIdentities = (
    worth_query_decl::BoundedVec<Row, 4096>,
    worth_query_decl::BoundedVec<EntityRef<Finding>, 4096>,
    worth_query_decl::BoundedVec<EntityRef<Connections>, 4096>,
);
#[derive(Debug, Default)]
pub struct PlantOut {
    pub parts: worth_query_decl::BoundedVec<Row, 4096>,
    pub findings: worth_query_decl::BoundedVec<EntityRef<Finding>, 4096>,
    pub connections: worth_query_decl::BoundedVec<EntityRef<Connections>, 4096>,
}
impl From<PlantIdentities> for PlantOut {
    fn from((parts, findings, connections): PlantIdentities) -> Self {
        Self {
            parts,
            findings,
            connections,
        }
    }
}

pub type Edit = EditAction;
#[worth_query_host::action(name = "release.edit", writes(Part, Station, Finding, Connections))]
pub fn edit_action(
    d: &mut Draft<'_, Plant, Edit>,
    ops: worth_query_decl::BoundedVec<PlantOp, 4096>,
) -> Result<PlantIdentities, Error> {
    let mut out = PlantOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            PlantOp::InsertPart { until_micros } => {
                out.parts.try_push(
                    d.insert(part_until(until_micros.map(Timestamp::from_unix_micros)))?,
                )?;
            }
            PlantOp::SetColor { row, color } => d.set(row, Part::COLOR, color)?,
            PlantOp::SetMargin { row, margin } => d.set(row, Part::MARGIN, margin)?,
            PlantOp::SetPrivate { row, private } => d.set(row, Part::PRIVATE, private)?,
            PlantOp::SetDiameter { row, diameter } => d.set(row, Part::DIAMETER, diameter)?,
            PlantOp::SetAnalysis { row, analysis } => d.set(row, Part::ANALYSIS, analysis)?,
            PlantOp::DeletePart { row } => d.delete(row)?,
            PlantOp::MovePartScope { row, scope } => {
                d.move_scope(row, worth_query_decl::ScopeKey::__from_raw_storage(scope))?
            }
            PlantOp::FoundFirst => {
                let station = Station { name: 1 };
                d.in_scope(SCOPE)
                    .insert_keyed(&TextKey(text("first")), station)?;
            }
            PlantOp::RequestFinding { row } => {
                out.findings
                    .try_push(d.request_answer::<Finding>(row)?.row())?;
            }
            PlantOp::RequestConnections { row } => {
                out.connections
                    .try_push(d.request_answer::<Connections>(row)?.row())?;
            }
        }
    }
    Ok((out.parts, out.findings, out.connections))
}

#[derive(WorthEntity)]
#[worth(name = "release.station", keyed = TextKey)]
pub struct Station {
    name: u64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "release.link", from = Station, to = Station, acyclic)]
pub struct Link;

/// The stations joined below one.
#[derive(WorthFold)]
#[worth(name = "release.joined", along = Link, node(Station::NAME), summary = ExactSum<u8>, custom_law)]
pub struct Joined;
impl FoldLaw for Joined {
    fn node(_: JoinedNode) -> ExactSum<u8> {
        ExactSum::of(1)
    }
}

/// Whether links join anything for a part, none of which is of it.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "release.links", question = EntityRef<Part>, output = u64, reads(Part::ANALYSIS), folds(Joined))]
pub struct Links;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "release.analyze", question = EntityRef<Part>, output = u64, memo(Part::ANALYSIS), reads(Part::ANALYSIS))]
pub struct Analyze;

#[derive(WorthEntity)]
#[worth(name = "release.finding", answers = Analyze)]
pub struct Finding {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Analyze>,
    #[worth(answer = person)]
    pub result: Option<u64>,
}

#[derive(WorthEntity)]
#[worth(name = "release.connections", answers = Links)]
pub struct Connections {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Links>,
    #[worth(answer)]
    pub result: Option<u64>,
}

#[derive(worth_query_decl::WorthApprovalCase)]
#[worth(name = "release.case", version = 3, reads(Finding::PART, Connections::PART, Part::DIAMETER, Part::MARGIN, Part::PRIVATE, Part::EXPIRES), subject = Part, output = Basis)]
pub struct ReleaseCaseOf;

const TWO: QuorumExpr = QuorumExpr::AtLeast {
    count: NonZeroU8::new(2).unwrap(),
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[worth_query_host::action(
    name = "release.land",
    subject = part,
    writes(Part::RELEASED, Part::ANALYSIS),
    quorum = TWO,
    approves = ReleaseCaseOf,
    with = PlantHooks
)]
pub fn release(
    d: &mut Draft<'_, Plant, Release>,
    hooks: &PlantHooks,
    part: Row,
    lot: u64,
    analysis: Option<EntityRef<Finding>>,
    links: Option<EntityRef<Connections>>,
    limit: Option<AnswerRef<Finding>>,
) -> Result<(), Error> {
    let _ = (lot, analysis, links, limit);
    if let Some(ref mut f) = *hooks.on_release.lock().unwrap() {
        f()?;
    }
    if let Some(val) = *hooks.set_analysis_on_release.lock().unwrap() {
        d.set(part, Part::ANALYSIS, val)?;
    }
    d.set(part, Part::RELEASED, true)
}

#[worth_query_host::action(name = "release.act_supply", subject = answer, writes(Part, Station, Finding, Connections))]
pub fn act_supply(
    d: &mut worth_query_host::Draft<'_, Plant, ActSupply>,
    answer: EntityRef<Finding>,
    value: u64,
) -> Result<(), worth_query_host::Error> {
    d.answer(answer, value)
}

#[worth_query_host::action(name = "release.request_finding", subject = row, writes(Finding))]
pub fn request_finding(
    d: &mut worth_query_host::Draft<'_, Plant, RequestFinding>,
    row: Row,
) -> Result<EntityRef<Finding>, worth_query_host::Error> {
    Ok(d.request_answer::<Finding>(row)?.row())
}

#[worth_query_host::action(name = "release.request_connections", subject = row, writes(Connections))]
pub fn request_connections(
    d: &mut worth_query_host::Draft<'_, Plant, RequestConnections>,
    row: Row,
) -> Result<EntityRef<Connections>, worth_query_host::Error> {
    Ok(d.request_answer::<Connections>(row)?.row())
}

worth_program! {
    pub struct Plant;
    name: "release",
    resources: [PlantHooks],
    declare: [Part, Station, Finding, Connections, Edit, RequestFinding, RequestConnections, Release, Joined, Analyze, Links, Link, ActSupply],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub(super) type Row = EntityRef<Part>;
pub(super) type User = Session<Plant>;
pub(super) type Plan = worth_query_host::Plan<Release>;

pub(super) fn part() -> Part {
    part_until(None)
}

pub(super) fn part_until(until: Option<Timestamp>) -> Part {
    Part {
        until,
        diameter: 10,
        margin: 5,
        color: 0,
        analysis: 7,
        released: false,
        private: 1,
        expires: Timestamp::from_unix_micros(1_000_010),
    }
}

pub(super) fn open(disk: &RamDisk, clock: Arc<ManualClock>) -> (Home<Plant>, PlantHooks) {
    let hooks = PlantHooks::default();
    let home = worth_query_open::HomeBuilder::<Plant>::new(RamMedia::new(disk), config_at(clock))
        .provide(hooks.clone())
        .bind_answer_check::<Finding>(|_, _, _, _| Ok(()))
        .bind_case::<Release>(|reads, row, input| {
            Ok(reads.case(Basis {
                analysis: input
                    .analysis
                    .map(|row| reads.answer_ref(row))
                    .transpose()?,
                links: input.links.map(|row| reads.answer_ref(row)).transpose()?,
                // A citation received on the wire owes the same walk.
                limit: input.limit,
                diameter: reads
                    .field(row, Part::DIAMETER)?
                    .present()
                    .ok_or_else(|| worth_query_host::Error::not_found_entity(row.id()))?,
                acceptable: reads
                    .field(row, Part::MARGIN)?
                    .present()
                    .ok_or_else(|| worth_query_host::Error::not_found_entity(row.id()))?
                    > 0,
                private: reads
                    .field(row, Part::PRIVATE)?
                    .present()
                    .ok_or_else(|| worth_query_host::Error::not_found_entity(row.id()))?,
                expires: reads
                    .field(row, Part::EXPIRES)?
                    .present()
                    .ok_or_else(|| worth_query_host::Error::not_found_entity(row.id()))?,
            }))
        })
        .bind_recipe::<Analyze>(|reads, row| {
            let analysis = reads.field(*row, Part::ANALYSIS)?.present();
            Ok(analysis.ok_or_else(|| worth_query_host::Error::not_found_entity(row.id()))?)
        })
        .bind_recipe::<Links>(|reads, _| {
            let station = EntityRef::keyed(SCOPE, &TextKey(text("first")))?;
            Ok(match reads.fold::<Joined>(station)? {
                Reduced::Complete(_) => 2,
                Reduced::Undisclosed => 1,
            })
        })
        .open()
        .unwrap()
        .0;
    (home, hooks)
}

pub(super) fn edit(user: &User, ops: Vec<PlantOp>) -> PlantOut {
    user.act(Edit {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    })
    .unwrap()
    .into()
}

pub(super) fn ask(user: &User, row: Row) -> EntityRef<Finding> {
    let answer = user.act(RequestFinding { row }).unwrap();
    supply(user, row, answer, 7);
    answer
}

pub(super) fn supply(user: &User, _row: Row, answer: EntityRef<Finding>, value: u64) {
    user.act(ActSupply { answer, value }).unwrap();
}

pub(super) fn ask_links(user: &User, row: Row) -> EntityRef<Connections> {
    user.act(RequestConnections { row }).unwrap()
}
