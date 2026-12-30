//! A document edit fans out into two overlapping projections. A later edit
//! consumes just one arm, then publishes another indexed span.
mod conformance;
mod independent;
use super::fixture::{config, entrant, principal, OWNER};
use crate::suite::fixture::Ordinal;
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, SpatialBox, WorthAction,
    WorthManagedIndex, WorthMultikeyIndex, WorthNameRole, WorthNamingScheme, WorthProducer,
    WorthSchema,
};
use worth_query_host::SnapshotRead;
use worth_query_host::{
    Acted, Home, IndexProbe, NamePlan, RamDisk, RamMedia, Run, Session, Value, MAIN,
};

#[derive(WorthSchema)]
#[worth(entity = "document")]
pub struct Document {
    pub edition: u64,
}

#[derive(WorthSchema)]
#[worth(entity="document.edit", disclosed_with=Document)]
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

#[derive(WorthSchema)]
#[worth(relation="document.depends_on",from=Edit,to=Edit,acyclic)]
pub struct DependsOn;

#[derive(WorthSchema)]
#[worth(entity="document.span",disclosed_with=Document, via=document, local_key=Ordinal)]
pub struct Span {
    pub document: EntityRef<Document>,
    pub start: i64,
    pub end: i64,
    pub weight: u64,
    pub area: SpatialBox<2>,
    pub tags: std::collections::BTreeSet<u64>,
}
#[derive(WorthManagedIndex)]
#[worth(index="document.windows",on=Span,interval(start,end))]
pub struct Windows;
#[derive(WorthManagedIndex)]
#[worth(index="document.starts",on=Span,ordered(start))]
pub struct Starts;
#[derive(WorthMultikeyIndex)]
#[worth(index="document.areas",on=Span,spatial(area))]
pub struct Areas;
#[derive(WorthMultikeyIndex)]
#[worth(index="document.weighted_areas",on=Span,spatial(weight; area))]
pub struct WeightedAreas;
#[derive(WorthMultikeyIndex)]
#[worth(index="document.tags",on=Span,each(tags))]
pub struct Tags;
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "document.roles")]
#[repr(u16)]
pub enum Role {
    Text = 1,
}
#[derive(WorthNamingScheme)]
#[worth(scheme="document.names",entity=Span,role=Role)]
pub struct Names;
#[derive(WorthProducer)]
#[worth(producer="document.transform", subject = Edit, output=u64, emits(Span), rank=Edit::POSITION, owner=Edit::DOCUMENT, footprint=global("arbitrary predecessor edges can span the entire document"), reads(Edit::{INPUT, OCCURRENCE, POSITION, SELECTED, START, WEIGHT}, Span::WEIGHT), outgoing(DependsOn), predecessor(DependsOn), probes(Tags, Areas, WeightedAreas, Starts, Windows))]
pub struct Transform;
#[derive(WorthAction)]
#[worth(action = "document.change", writes(Edit, Document, DependsOn))]
pub struct Change {}

worth_program! {
    pub struct Documents;
    name:"documents",
    entities:[Document,Edit,Span],
    relations:[DependsOn],
    actions:[Change],
    indexes:[Windows,Starts,Areas,WeightedAreas,Tags],
    naming:[Names],
    producers:[Transform],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
type Calls = Arc<Mutex<Vec<u64>>>;
type Step = EntityRef<Edit>;

fn area(start: i64) -> SpatialBox<2> {
    let x = start as f64;
    SpatialBox::new([x, 0.0], [x + 2.0, 1.0]).unwrap()
}
fn read_weight(
    r: &mut worth_query_host::ProducerReads<'_, '_, '_>,
    id: Step,
    input: u64,
) -> Result<u64, worth_query_host::Unproduced> {
    let mut weight = r.field(id, Edit::WEIGHT)?;
    let parents = if input == 0 {
        Vec::new()
    } else {
        r.neighbors::<DependsOn>(id)?
    };
    for &parent in &parents {
        if r.field(parent, Edit::POSITION)? != input {
            continue;
        }
        let at = if input == 1 { 21 } else { 5 };
        let hits =
            r.probe_predecessor::<DependsOn, Windows>(parent, &IndexProbe::Stab(Value::Int(at)))?;
        let spatial = IndexProbe::overlapping(area(at)).unwrap();
        assert_eq!(
            hits,
            r.probe_predecessor::<DependsOn, Areas>(parent, &spatial)?
        );
        let tags = IndexProbe::Exact(Value::UInt(at as u64));
        let range = IndexProbe::Range(Value::UInt(at as u64), Value::UInt(at as u64 + 1));
        assert_eq!(hits, r.probe_predecessor::<DependsOn, Tags>(parent, &tags)?);
        assert_eq!(
            hits,
            r.probe_predecessor::<DependsOn, Tags>(parent, &range)?
        );
        let seek = IndexProbe::pred([Value::Int(at)]);
        let before = r.probe_predecessor::<DependsOn, Starts>(parent, &seek)?;
        if !hits.is_empty() {
            assert_eq!(hits, before);
        }
        for span in hits {
            let name = r.name_of(span.id())?;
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
            weight += r.field(span, Span::WEIGHT)?;
        }
    }
    Ok(weight)
}

fn open(disk: &RamDisk, calls: Calls) -> Home<Documents> {
    Home::<Documents>::builder(RamMedia::new(disk), config())
        .produce_rows::<Transform, Edit>(move |r, id, rows| {
            let position = r.field(id, Edit::POSITION)?;
            calls.lock().unwrap().push(position);
            let input = r.field(id, Edit::INPUT)?;
            if let Some(parent) = r.field(id, Edit::SELECTED)? {
                let hits = match input {
                    2 => r.probe_predecessor::<DependsOn, Tags>(
                        parent,
                        &IndexProbe::Exact(Value::UInt(5)),
                    )?,
                    3 => r.probe_predecessor::<DependsOn, Tags>(
                        parent,
                        &IndexProbe::Range(Value::UInt(5), Value::UInt(6)),
                    )?,
                    4 => r.probe_predecessor::<DependsOn, Areas>(
                        parent,
                        &IndexProbe::overlapping(area(5)).unwrap(),
                    )?,
                    5 => r.probe_predecessor::<DependsOn, WeightedAreas>(
                        parent,
                        &IndexProbe::overlapping_in(1_u64, area(5)).unwrap(),
                    )?,
                    6 => r.probe_predecessor::<DependsOn, Starts>(
                        parent,
                        &IndexProbe::pred([Value::Int(5)]),
                    )?,
                    _ => r.probe_predecessor::<DependsOn, Windows>(
                        parent,
                        &IndexProbe::Stab(Value::Int(5)),
                    )?,
                };
                return Ok(hits.len() as u64);
            }
            let weight = read_weight(r, id, input)?;
            let start = r.field(id, Edit::START)?;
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
                        i64::try_from(r.field(id, Edit::OCCURRENCE)?).unwrap(),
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
    s.act::<Change, _>(Run::Fresh, s.principal(), None, |d| {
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
        Ok([root, a, b, join, last])
    })
    .and_then(Acted::executed)
    .unwrap()
    .0
}
fn result(s: &Session<Documents>, id: Step) -> u64 {
    s.pin()
        .unwrap()
        .produced::<Transform, _>(id)
        .unwrap()
        .unwrap()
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
    s.act::<Change, _>(Run::Fresh, s.principal(), None, |d| {
        d.set(step, Edit::START, start)
    })
    .and_then(Acted::executed)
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
    assert!(hidden
        .pin()
        .unwrap()
        .produced::<Transform, _>(join)
        .is_err());
    let before = s
        .preview_act::<Change, _, _>(
            who,
            None,
            |d| d.set(a, Edit::START, 12),
            |_, p| p.produced::<Transform, _>(last),
        )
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
    let cycle = s
        .act::<Change, _>(Run::Fresh, who, None, |d| d.relate::<DependsOn>(root, last))
        .and_then(Acted::executed);
    assert!(cycle.is_err());
    let walk = s
        .pin()
        .unwrap()
        .walk::<DependsOn>(
            root,
            worth_query_host::EdgeDirection::Out,
            worth_query_host::WalkLimit::new(8, 16),
        )
        .unwrap();
    assert!(!walk.truncated() && walk.rows().all(|r| r.entity() != last.id()));
    let branches = s.branches();
    let fork = branches.create("alternate").unwrap();
    move_span(&s, b, 11);
    branches.switch(fork).unwrap();
    move_span(&s, a, -1);
    branches.switch(MAIN).unwrap();
    let review = branches.review(fork).unwrap();
    assert!(review.conflicts().is_empty());
    assert_eq!(result(&s, join), 6);
    branches
        .merge_branch(fork, Some(review.digest()), None)
        .unwrap();
    assert_eq!(result(&s, last), 1);
    home.checkpoint().unwrap();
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
            .probe::<Windows>(&IndexProbe::Stab(Value::Int(5)))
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
    s.act::<Change, _>(Run::Fresh, who, None, |d| {
        if !retire {
            d.set(a, Edit::START, -1)?;
        }
        d.set(b, Edit::OCCURRENCE, 2)?;
        d.set(b, Edit::WEIGHT, 3)?;
        d.set(b, Edit::START, 4)
    })
    .and_then(Acted::executed)
    .unwrap();
    if retire {
        assert_eq!(span(), original);
    }
    assert_eq!(s.pin().unwrap().name_of(span()).unwrap(), Some(name));
    assert_eq!(result(&s, join), 0);
    s.act::<Change, _>(Run::Fresh, who, None, |d| d.set(join, Edit::INPUT, 3))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(result(&s, join), 6);
    assert_eq!(result(&s, last), 1);
}
