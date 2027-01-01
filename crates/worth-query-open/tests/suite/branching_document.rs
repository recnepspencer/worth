//! A document edit fans out into two overlapping projections. A later edit
//! consumes just one arm, then publishes another indexed span.
use worth_query_ops::OpsReadExt;
mod conformance;
mod independent;
use super::fixture::{config, entrant, principal, OWNER};
use crate::suite::fixture::Ordinal;
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    advanced_naming::WorthNameRole, advanced_naming::WorthNamingScheme, worth_program,
    BranchAuthorization, EntityRef, RebacPolicy, SpatialBox, WorthEntity, WorthIndex,
    WorthProducer,
};
use worth_query_host::{Home, Session, MAIN};
use worth_query_open::{advanced_naming::NamePlan, RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "document")]
pub struct Document {
    pub edition: u64,
}

#[derive(WorthEntity)]
#[worth(name="document.edit", disclosed_with=Document)]
pub struct Edit {
    pub document: EntityRef<Document>,
    pub position: u64,
    pub input: u64,
    #[worth(weak_ref = "the selected input may be removed")]
    pub selected: Option<EntityRef<Edit>>,
    pub occurrence: u64,
    pub weight: u64,
    pub start: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="document.depends_on",from=Edit,to=Edit,acyclic)]
pub struct DependsOn;

#[derive(WorthEntity)]
#[worth(name="document.span",disclosed_with=Document, via=document, local_key=Ordinal)]
pub struct Span {
    pub document: EntityRef<Document>,
    pub start: i64,
    pub end: i64,
    pub weight: u64,
    pub area: SpatialBox<2>,
    pub tags: std::collections::BTreeSet<u64>,
}
#[derive(WorthIndex)]
#[worth(name="document.windows",on=Span,interval(start,end))]
pub struct Windows;
#[derive(WorthIndex)]
#[worth(name="document.starts",on=Span,ordered(start))]
pub struct Starts;
#[derive(WorthIndex)]
#[worth(name="document.areas",on=Span,spatial(area))]
pub struct Areas;
#[derive(WorthIndex)]
#[worth(name="document.weighted_areas",on=Span,spatial(weight; area))]
pub struct WeightedAreas;
#[derive(WorthIndex)]
#[worth(name="document.tags",on=Span,each(tags))]
pub struct Tags;
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "document.roles")]
#[repr(u16)]
pub enum Role {
    Text = 1,
}
#[derive(WorthNamingScheme)]
#[worth(name="document.names",entity=Span,role=Role)]
pub struct Names;
#[derive(WorthProducer)]
#[worth(names(Names), name="document.transform", subject = Edit, output=u64, emits(Span), rank=Edit::POSITION, owner=Edit::DOCUMENT, footprint=global("arbitrary predecessor edges can span the entire document"), reads(Edit::{INPUT, OCCURRENCE, POSITION, SELECTED, START, WEIGHT}, Span::WEIGHT), outgoing(DependsOn), predecessor(DependsOn), probes(Tags, Areas, WeightedAreas, Starts, Windows))]
pub struct Transform;
#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "document.change_op")]
#[repr(u8)]
pub enum DocOp {
    SeedDiamond = 1,
    SeedReaders = 2,
    SetStart { row: Step, start: i64 } = 3,
    SetOccurrence { row: Step, occurrence: u64 } = 4,
    SetWeight { row: Step, weight: u64 } = 5,
    SetSelected { row: Step, selected: Option<Step> } = 6,
    RelateDependsOn { from: Step, to: Step } = 7,
    UnrelateDependsOn { from: Step, to: Step } = 8,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.doc_out",version=1,life=owner)]
pub struct DocOut {
    pub steps: worth_query_decl::BoundedVec<Step, 4096>,
}

#[worth_query_host::action(name = "document.change", writes(Edit, Document, DependsOn))]
pub fn change(
    d: &mut worth_query_host::Draft<'_, Documents, Change>,
    ops: worth_query_decl::BoundedVec<DocOp, 4096>,
) -> Result<DocOut, worth_query_host::Error> {
    let mut out = DocOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            DocOp::SeedDiamond => {
                let document = d.insert(Document { edition: 1 })?;
                let mut insert = |position, input, weight, start| {
                    d.insert(Edit {
                        document,
                        position,
                        input,
                        selected: None,
                        occurrence: position,
                        weight,
                        start,
                    })
                };
                let root = insert(1, 0, 3, 20)?;
                let a = insert(2, 1, 3, 4)?;
                let b = insert(3, 1, 0, 4)?;
                let join = insert(4, 2, 0, 4)?;
                let last = insert(5, 4, 1, 4)?;
                for (child, parent) in [(a, root), (b, root), (join, a), (join, b), (last, join)] {
                    d.relate::<DependsOn>(child, parent)?;
                }
                out.steps.try_extend([root, a, b, join, last])?;
            }
            DocOp::SeedReaders => {
                let document = d.insert(Document { edition: 1 })?;
                let other = d.insert(Document { edition: 2 })?;
                let author = |position, start| Edit {
                    document,
                    position,
                    input: 0,
                    occurrence: position,
                    weight: 1,
                    start,
                    selected: None,
                };
                let a = d.insert(author(1, 12))?;
                let b = d.insert(author(2, 4))?;
                out.steps.try_push(a)?;
                out.steps.try_push(b)?;
                for input in 1..=6 {
                    let child = d.insert(Edit {
                        input,
                        selected: Some(a),
                        ..author(2 + input, -1)
                    })?;
                    d.relate::<DependsOn>(child, a)?;
                    out.steps.try_push(child)?;
                }
                let remote = d.insert(Edit {
                    document: other,
                    occurrence: 10,
                    ..author(1, 12)
                })?;
                let foreign = d.insert(Edit {
                    document: other,
                    input: 1,
                    selected: Some(remote),
                    ..author(9, -1)
                })?;
                d.relate::<DependsOn>(foreign, remote)?;
                out.steps.try_push(foreign)?;
            }
            DocOp::SetStart { row, start } => d.set(row, Edit::START, start)?,
            DocOp::SetOccurrence { row, occurrence } => d.set(row, Edit::OCCURRENCE, occurrence)?,
            DocOp::SetWeight { row, weight } => d.set(row, Edit::WEIGHT, weight)?,
            DocOp::SetSelected { row, selected } => d.set(row, Edit::SELECTED, selected)?,
            DocOp::RelateDependsOn { from, to } => d.relate::<DependsOn>(from, to)?,
            DocOp::UnrelateDependsOn { from, to } => d.unrelate::<DependsOn>(from, to)?,
        }
    }
    Ok(out)
}

#[worth_query_host::action(name = "documents.set_edit_start", writes(Edit::START))]
pub fn set_edit_start(
    d: &mut worth_query_host::Draft<'_, Documents, SetEditStart>,
    row: worth_query_decl::EntityRef<Edit>,
    value: i64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Edit::START, value)
}

#[worth_query_host::action(name = "documents.relate_depends_on", writes(DependsOn))]
pub fn relate_depends_on(
    d: &mut worth_query_host::Draft<'_, Documents, RelateDependsOn>,
    from: worth_query_decl::EntityRef<Edit>,
    to: worth_query_decl::EntityRef<Edit>,
) -> Result<(), worth_query_host::Error> {
    d.relate::<DependsOn>(from, to)
}

#[worth_query_host::action(name = "documents.set_edit_input", writes(Edit::INPUT))]
pub fn set_edit_input(
    d: &mut worth_query_host::Draft<'_, Documents, SetEditInput>,
    row: worth_query_decl::EntityRef<Edit>,
    value: u64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Edit::INPUT, value)
}

worth_program! {
    pub struct Documents;
    name:"documents",




    declare: [Windows,Starts,Areas,WeightedAreas,Tags, Document,Edit,Span, Transform, Change, Names, DependsOn, SetEditStart, RelateDependsOn, SetEditInput],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
type Calls = Arc<Mutex<Vec<u64>>>;
type Step = EntityRef<Edit>;

fn area(start: i64) -> SpatialBox<2> {
    let x = start as f64;
    SpatialBox::new([x, 0.0], [x + 2.0, 1.0]).unwrap()
}
fn read_weight(
    r: &mut worth_query_open::ProducerReads<'_, Transform>,
    id: Step,
    input: u64,
) -> Result<u64, worth_query_open::ProducerStop> {
    let mut weight = r.read_field(id, Edit::WEIGHT)?;
    let parents = if input == 0 {
        Vec::new()
    } else {
        r.outgoing::<DependsOn>(id)?
    };
    for &parent in &parents {
        if r.read_field(parent, Edit::POSITION)? != input {
            continue;
        }
        let at = if input == 1 { 21 } else { 5 };
        let hits = r.predecessor::<DependsOn, Windows>(parent, at)?;
        let spatial = area(at);
        assert_eq!(hits, r.predecessor::<DependsOn, Areas>(parent, spatial)?);
        let tags = worth_query_host::SetProbe::Exact(at as u64);
        let range = worth_query_host::SetProbe::Range(at as u64, at as u64 + 1);
        assert_eq!(hits, r.predecessor::<DependsOn, Tags>(parent, tags)?);
        assert_eq!(hits, r.predecessor::<DependsOn, Tags>(parent, range)?);
        let seek = worth_query_host::OrderedProbe::pred(at);
        let before = r.predecessor::<DependsOn, Starts>(parent, seek)?;
        if !hits.is_empty() {
            assert_eq!(hits, before);
        }
        for span in hits {
            let name = r.name_of::<Names>(span.id())?;
            if input == 3 {
                assert!(name.is_some());
            }
            if let Some(name) = name {
                for &other in &parents {
                    if other != parent {
                        assert_eq!(r.predecessor_named::<DependsOn, Span>(other, name)?, None);
                    }
                }
                assert_eq!(
                    r.predecessor_named::<DependsOn, Span>(parent, name)?,
                    Some(span)
                );
            }
            weight += r.read_field(span, Span::WEIGHT)?;
        }
    }
    Ok(weight)
}

fn open(disk: &RamDisk, calls: Calls) -> Home<Documents> {
    worth_query_open::HomeBuilder::<Documents>::new(RamMedia::new(disk), config())
        .bind_row_producer::<Transform>(move |r, id, rows| {
            let position = r.read_field(id, Edit::POSITION)?;
            calls.lock().unwrap().push(position);
            let input = r.read_field(id, Edit::INPUT)?;
            if let Some(parent) = r.read_field(id, Edit::SELECTED)? {
                let hits = match input {
                    2 => r.predecessor::<DependsOn, Tags>(
                        parent,
                        worth_query_host::SetProbe::Exact(5),
                    )?,
                    3 => r.predecessor::<DependsOn, Tags>(
                        parent,
                        worth_query_host::SetProbe::Range(5, 6),
                    )?,
                    4 => r.predecessor::<DependsOn, Areas>(parent, area(5))?,
                    5 => r.predecessor::<DependsOn, WeightedAreas>(parent, (1_u64, area(5)))?,
                    6 => r.predecessor::<DependsOn, Starts>(
                        parent,
                        worth_query_host::OrderedProbe::pred(5),
                    )?,
                    _ => r.predecessor::<DependsOn, Windows>(parent, 5)?,
                };
                return Ok(hits.len() as u64);
            }
            let weight = read_weight(r, id, input)?;
            let start = r.read_field(id, Edit::START)?;
            if start >= 0 {
                let slot = rows.put(
                    Ordinal(0),
                    NewSpan {
                        start,
                        end: start + 2,
                        weight,
                        area: area(start),
                        tags: (start as u64..=start as u64 + 2).collect(),
                    },
                )?;
                rows.name(
                    slot,
                    NamePlan::birth::<Names>(&Ordinal(
                        i64::try_from(r.read_field(id, Edit::OCCURRENCE)?).unwrap(),
                    )),
                )?;
            }
            Ok(weight)
        })
        .open()
        .unwrap()
        .0
}
fn seed(s: &Session<Documents>) -> [Step; 5] {
    s.act(Change {
        ops: worth_query_decl::BoundedVec::new(vec![DocOp::SeedDiamond]).unwrap(),
    })
    .unwrap()
    .steps
    .try_into()
    .unwrap()
}
fn result(s: &Session<Documents>, id: Step) -> u64 {
    s.pin().unwrap().output::<Transform>(id).unwrap().unwrap()
}
#[test]
fn diamond_reads_only_the_selected_predecessor() {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let home = open(&disk, calls.clone());
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let [_, a, b, join, last] = seed(&s);
    assert_eq!(result(&s, a) + result(&s, b), 9);
    assert_eq!(result(&s, join), 6);
    assert_eq!(result(&s, last), 7);
}

fn move_span(s: &Session<Documents>, step: Step, start: i64) {
    s.act(SetEditStart {
        row: step,
        value: start,
    })
    .unwrap();
}
#[test]
fn empty_ranges_retract_and_recover_without_sibling_work() {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let home = open(&disk, calls.clone());
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let [root, a, b, join, last] = seed(&s);
    let hidden = home.session(entrant(&home, "visitor")).unwrap();
    assert!(hidden.pin().unwrap().output::<Transform>(join).is_err());
    let before = s
        .with(SetEditStart { row: a, value: 12 })
        .and_then(|staged| staged.into_inspected(|_, p| p.output::<Transform>(last)))
        .unwrap();
    assert_eq!(before, Some(1));
    assert_eq!(result(&s, last), 7);
    calls.lock().unwrap().clear();
    move_span(&s, b, 5);
    assert_eq!(*calls.lock().unwrap(), [3]);
    assert_eq!(result(&s, join), 6);
    calls.lock().unwrap().clear();
    move_span(&s, a, 12);
    assert!(!calls.lock().unwrap().contains(&3));
    assert_eq!(result(&s, join), 0);
    assert_eq!(result(&s, last), 1);
    move_span(&s, a, 4);
    assert_eq!(result(&s, last), 7);
    let cycle = s.act(RelateDependsOn {
        from: root,
        to: last,
    });
    assert!(cycle.is_err());
    let walk = s
        .pin()
        .unwrap()
        .walk::<DependsOn>(
            root,
            worth_query_decl::lowering::EdgeDirection::Out,
            worth_query_ops::WalkLimit::new(8, 16),
        )
        .unwrap();
    assert!(!walk.truncated() && walk.rows().all(|r| r.entity() != last.id()));
    let branches = s.branches();
    let fork = branches.create("alternate").unwrap();
    move_span(&s, b, 11);
    branches.switch(fork).unwrap();
    move_span(&s, a, -1);
    branches.switch(MAIN).unwrap();
    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    assert!(review.conflicts().is_empty());
    assert_eq!(result(&s, join), 6);
    branches
        .merge_branch(fork, Some(review.digest().unwrap()), None)
        .unwrap();
    assert_eq!(result(&s, last), 1);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(hidden);
    drop(s);
    drop(home);
    calls.lock().unwrap().clear();
    let home = open(&disk, calls.clone());
    let s = home.session(who).unwrap();
    assert_eq!(result(&s, last), 1);
    assert!(calls.lock().unwrap().is_empty());
    move_span(&s, b, 4);
    assert_eq!(*calls.lock().unwrap(), [3]);
    move_span(&s, a, 4);
    assert_eq!(result(&s, last), 7);
}

#[test]
fn a_live_name_moves_to_the_new_writer() {
    handover(false);
}

#[test]
fn a_retired_occurrence_recovers_its_identity_under_a_new_writer() {
    handover(true);
}

fn handover(retire: bool) {
    let home = open(&RamDisk::new(), Calls::default());
    let who = principal(&home, "author", OWNER);
    let s = home.session(who).unwrap();
    let [_, a, b, join, last] = seed(&s);
    move_span(&s, b, -1);
    let span = || {
        s.pin()
            .unwrap()
            .probe::<Windows>(5)
            .unwrap()
            .into_iter()
            .find(|row| row.decode().unwrap().weight == 6)
            .unwrap()
            .entity()
    };
    move_span(&s, join, 15);
    let original = span();
    let name = s.pin().unwrap().name_of(original).unwrap().unwrap();
    if retire {
        move_span(&s, a, -1);
        assert_eq!(result(&s, join), 0);
    }
    let mut ops = Vec::new();
    if !retire {
        ops.push(DocOp::SetStart { row: a, start: -1 });
    }
    ops.extend([
        DocOp::SetOccurrence {
            row: b,
            occurrence: 2,
        },
        DocOp::SetWeight { row: b, weight: 3 },
        DocOp::SetStart { row: b, start: 4 },
    ]);
    s.act(Change {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    })
    .unwrap();
    if retire {
        assert_eq!(span(), original);
    }
    assert_eq!(s.pin().unwrap().name_of(span()).unwrap(), Some(name));
    assert_eq!(result(&s, join), 0);
    s.act(SetEditInput {
        row: join,
        value: 3,
    })
    .unwrap();
    assert_eq!(result(&s, join), 6);
    assert_eq!(result(&s, last), 1);
}
