//! Refined dispatch orders names across ranks as well as stages.
//!
//! A stock and eight disjoint cuts. Each cut needs the stock's whole
//! chain first. The cuts then share a frontier at each of seven stages,
//! including the stage whose extent comes from Influence.
mod departures;
use super::*;
use crate::suite::fixture::{principal, OWNER};
use std::sync::{
    atomic::{AtomicUsize, Ordering::SeqCst},
    Condvar,
};
use std::time::Duration;
use worth_query_host::{Acted, Run};

#[derive(WorthSchema)]
#[worth(entity = "cut.contribution", disclosed_with = Frame)]
pub struct Contribution {
    pub frame: EntityRef<Frame>,
    pub position: u64,
}

#[derive(WorthAction)]
#[worth(action = "cut.build", writes(Frame, Contribution))]
pub struct Cut {}

#[derive(WorthSchema)]
#[worth(entity = "cut.feature_row", disclosed_with = Frame)]
pub struct FeatureRow {
    pub frame: EntityRef<Frame>,
    pub position: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "cut.discovery", disclosed_with = Frame)]
pub struct Discovery {
    pub frame: EntityRef<Frame>,
    pub position: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "cut.part", disclosed_with = Frame)]
pub struct Part {
    pub frame: EntityRef<Frame>,
    pub position: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "cut.result_row", disclosed_with = Frame)]
pub struct ResultRow {
    pub frame: EntityRef<Frame>,
    pub position: u64,
}

#[derive(WorthSchema)]
#[worth(relation = "cut.part_of", from = Contribution, to = Part)]
pub struct PartOf;

#[derive(WorthNamingScheme)]
#[worth(scheme = "cut.parts", entity = Part, role = Role)]
pub struct Parts;

#[derive(WorthProducer)]
#[worth(producer = "cut.feature", evaluation = fresh, output = u64,
    reads(Contribution), required, emits(FeatureRow),
    rank = Contribution::POSITION, owner = Contribution::FRAME)]
pub struct Feature;

#[derive(WorthProducer)]
#[worth(producer = "cut.discover", evaluation = fresh, output = u64,
    reads(Contribution), required, emits(Discovery),
    rank = Contribution::POSITION, owner = Contribution::FRAME, after(Feature))]
pub struct Discover;

#[derive(WorthProducer)]
#[worth(producer = "cut.influence", evaluation = fresh, output = u64,
    reads(Contribution), required,
    rank = Contribution::POSITION, owner = Contribution::FRAME, after(Discover))]
pub struct Influence;

#[derive(WorthProducer)]
#[worth(producer = "cut.instance", evaluation = fresh, output = u64,
    reads(Contribution), required, emits(Part, PartOf),
    rank = Contribution::POSITION, owner = Contribution::FRAME, footprint = Influence)]
pub struct Instance;

#[derive(WorthProducer)]
#[worth(producer = "cut.evaluate_member", evaluation = fresh, output = u64,
    reads(Part), required, emits(ResultRow),
    rank = Contribution::POSITION, owner = Contribution::FRAME)]
pub struct EvaluateMember;

#[derive(WorthProducer)]
#[worth(producer = "cut.member_summary", evaluation = fresh, output = u64,
    reads(Contribution, Part), required,
    rank = Contribution::POSITION, owner = Contribution::FRAME, after(EvaluateMember))]
pub struct MemberSummary;

#[derive(WorthProducer)]
#[worth(producer = "cut.project_member_boundary", evaluation = fresh, output = u64,
    reads(Contribution), required,
    rank = Contribution::POSITION, owner = Contribution::FRAME, after(Instance))]
pub struct ProjectMemberBoundary;

#[derive(WorthProducer)]
#[worth(producer = "cut.named_support", evaluation = fresh, output = u64,
    reads(Contribution), required,
    rank = Contribution::POSITION, owner = Contribution::FRAME, after(Instance))]
pub struct NamedSupport;

#[derive(WorthProducer)]
#[worth(producer = "cut.project_boundary", evaluation = fresh, output = u64,
    reads(Contribution, Part), required,
    rank = Contribution::POSITION, owner = Contribution::FRAME, after(MemberSummary))]
pub struct ProjectBoundary;

#[derive(WorthProducer)]
#[worth(producer = "cut.partition", evaluation = fresh, output = u64,
    reads(Frame), required, emits(Stud))]
pub struct Partition;

#[derive(WorthProducer)]
#[worth(producer = "cut.publish", evaluation = fresh, output = u64,
    reads(Frame), required, emits(Peg), after(Partition))]
pub struct Publish;

#[derive(WorthProducer)]
#[worth(producer = "cut.name_cell", evaluation = fresh, output = u64,
    reads(Frame), required, emits(Tag), after(Publish))]
pub struct NameCell;

worth_program! {
    pub struct Machining;
    name: "cut.core",
    entities: [Frame, Contribution, FeatureRow, Discovery, Part, ResultRow, Stud, Peg, Tag],
    relations: [PartOf],
    actions: [Cut],
    producers: [Feature, Discover, Influence, Instance, EvaluateMember, MemberSummary,
        ProjectMemberBoundary, NamedSupport, ProjectBoundary, Partition, Publish, NameCell],
    naming: [Parts, StudNames, PegNames, TagNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Default)]
struct Overlap {
    active: AtomicUsize,
    peak: AtomicUsize,
    open: Mutex<bool>,
    changed: Condvar,
}

impl Overlap {
    // A serial regression must still finish so the receipt is observable.
    fn meet(&self) {
        let active = self.active.fetch_add(1, SeqCst) + 1;
        self.peak.fetch_max(active, SeqCst);
        let open = self.open.lock().unwrap();
        if active == 4 {
            self.changed.notify_all();
        }
        let (mut open, _) = self
            .changed
            .wait_timeout_while(open, Duration::from_secs(5), |open| {
                !*open && self.peak.load(SeqCst) < 4
            })
            .unwrap();
        *open = true;
        self.changed.notify_all();
        self.active.fetch_sub(1, SeqCst);
    }
}

fn checked(
    r: &mut ProducerReads<'_, '_, '_>,
    part: EntityRef<Part>,
    named: bool,
) -> Result<u64, Unproduced> {
    if r.name_of(part.id())?.is_some() != named {
        return Err(Unproduced::refused("unsettled part name"));
    }
    r.field(part, Part::POSITION)
}

fn machining(named: bool, probe: Arc<Overlap>) -> Home<Machining> {
    let policy = ExecutionRequestPolicy::Automatic(4.try_into().unwrap());
    let extent = |position| {
        if position == 0 {
            Footprint::All
        } else {
            Footprint::Keys(vec![position])
        }
    };
    Home::<Machining>::builder(RamMedia::new(&RamDisk::new()), config().workers(policy))
        .footprint(Contribution::POSITION, extent)
        .stage_footprint::<Instance>(1, move |position| extent(position).into())
        .produce_rows::<Feature, Contribution>(|r, id, rows| {
            let position = r.field(id, Contribution::POSITION)?;
            if position != 0 {
                let stock = r.earlier::<Contribution>()?[0];
                if r.produced::<Discover, _>(stock)? != Some(0) {
                    return Err(Unproduced::refused("missing stock discovery"));
                }
            }
            let frame = r.field(id, Contribution::FRAME)?;
            rows.put(b"feature", FeatureRow { frame, position })?;
            Ok(position)
        })
        .produce_rows::<Discover, Contribution>(|r, id, rows| {
            let position = r.produced::<Feature, _>(id)?.unwrap();
            let frame = r.field(id, Contribution::FRAME)?;
            rows.put(b"discovery", Discovery { frame, position })?;
            Ok(position)
        })
        .produce::<Influence, Contribution>(|r, id| Ok(r.produced::<Discover, _>(id)?.unwrap()))
        .produce_rows::<Instance, Contribution>(move |r, id, rows| {
            let position = r.produced::<Influence, _>(id)?.unwrap();
            let frame = r.field(id, Contribution::FRAME)?;
            if position != 0 {
                probe.meet();
            }
            let slot = rows.put(b"part", Part { frame, position })?;
            rows.link::<PartOf>(id.into(), slot.clone().into())?;
            if named {
                rows.name(slot, NamePlan::birth::<Parts>(&position.to_le_bytes()))?;
            }
            Ok(position)
        })
        .produce_rows::<EvaluateMember, Part>(move |r, id, rows| {
            let position = checked(r, id, named)?;
            let frame = r.field(id, Part::FRAME)?;
            rows.put(b"result", ResultRow { frame, position })?;
            Ok(position)
        })
        .produce::<MemberSummary, Contribution>(move |r, id| {
            let part = r.neighbors::<PartOf>(id)?[0];
            checked(r, part, named)
        })
        .produce::<ProjectMemberBoundary, Contribution>(|r, id| {
            Ok(r.produced::<Instance, _>(id)?.unwrap())
        })
        .produce::<NamedSupport, Contribution>(|r, id| Ok(r.produced::<Instance, _>(id)?.unwrap()))
        .produce::<ProjectBoundary, Contribution>(move |r, id| {
            let part = r.neighbors::<PartOf>(id)?[0];
            Ok(checked(r, part, named)? + r.produced::<MemberSummary, _>(id)?.unwrap())
        })
        .produce_terminal_rows::<Partition, Frame>(|_, frame, rows| {
            let slot = rows.put(
                b"one",
                Stud {
                    frame,
                    key: text("one"),
                    length: 1,
                },
            )?;
            rows.name(slot, NamePlan::birth::<StudNames>(b"one"))?;
            Ok(1)
        })
        .produce_terminal_rows::<Publish, Frame>(|r, frame, rows| {
            assert_eq!(r.produced::<Partition, _>(frame)?, Some(1));
            let slot = rows.put(
                b"one",
                Peg {
                    frame,
                    key: text("one"),
                    length: 1,
                },
            )?;
            rows.name(slot, NamePlan::birth::<PegNames>(b"one"))?;
            Ok(1)
        })
        .produce_terminal_rows::<NameCell, Frame>(|r, frame, rows| {
            assert_eq!(r.produced::<Publish, _>(frame)?, Some(1));
            let slot = rows.put(
                b"one",
                Tag {
                    frame,
                    key: text("one"),
                    length: 1,
                },
            )?;
            rows.name(slot, NamePlan::birth::<TagNames>(b"one"))?;
            Ok(1)
        })
        .open()
        .unwrap()
        .0
}

fn separated_cuts(named: bool) {
    let overlap = Arc::<Overlap>::default();
    let home = machining(named, overlap.clone());
    let who = principal(&home, "machinist", OWNER);
    let s = home.session(who).unwrap();
    let (ids, receipt) = s
        .act::<Cut, _>(Run::Fresh, who, None, |d| {
            let frame = d.insert(Frame { revision: 0 })?;
            let mut ids = Vec::new();
            for position in 0..=8 {
                ids.push(d.insert(Contribution { frame, position })?);
            }
            Ok(ids)
        })
        .and_then(Acted::executed)
        .unwrap();
    let report = receipt.derived();
    let peak = overlap.peak.load(SeqCst);
    assert_eq!(peak, 4, "named={named} {report:?}");
    assert_eq!((report.dag_waves, report.dag_nodes_executed), (14, 63));
    let pin = s.pin().unwrap();
    for (rank, id) in (0..).zip(ids) {
        assert_eq!(
            pin.produced::<ProjectBoundary, _>(id).unwrap(),
            Some(2 * rank)
        );
    }
}

#[test]
fn disjoint_instances_share_four_workers_with_terminal_names() {
    separated_cuts(false);
}

#[test]
fn disjoint_named_instances_share_four_workers_before_their_readers() {
    separated_cuts(true);
}

#[test]
fn an_earlier_rank_sees_the_later_layouts_explicit_retirement() {
    departures::check(departures::Change::Retire);
}

#[test]
fn an_earlier_rank_sees_the_later_layouts_omitted_stud_as_retired() {
    departures::check(departures::Change::Omit);
}

#[test]
fn an_earlier_rank_sees_its_split_side_when_a_later_layout_completes_the_split() {
    departures::check(departures::Change::Split);
}
