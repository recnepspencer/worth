//! A layout can provisionally omit a stud until an earlier rank's peg
//! changes. Its identity and authored link must survive the boundary.
use super::*;
use crate::suite::fixture::{principal, OWNER};
use std::sync::OnceLock;
use worth_query_decl::{Action, Producer, Relation, WorthManagedIndex, WorthProgram};
use worth_query_host::{Acted, HomeBuilder, IndexProbe, Run, Value};

#[derive(WorthSchema)]
#[worth(relation = "rigging.note", from = Frame, to = Stud, on_delete = detach)]
pub struct Note;

#[derive(WorthManagedIndex)]
#[worth(index = "rigging.lengths", on = Peg, ordered(length))]
pub struct Lengths;

#[derive(WorthAction)]
#[worth(action = "rigging.annotate", writes(Frame, Member, Note))]
pub struct Annotate {}

#[derive(WorthProducer)]
#[worth(producer = "rigging.lift", evaluation = fresh, output = u64,
        reads(Member, Stud, Peg), required, emits(Peg), rank = Member::POSITION,
        owner = Member::FRAME, stage = 1, footprint = Layout)]
pub struct Lift;

worth_program! {
    pub struct Authored;
    name: "rigging.authored",
    entities: [Frame, Member, Stud, Peg],
    relations: [Note],
    indexes: [Lengths],
    actions: [Annotate],
    producers: [Layout, Raise],
    queries: [Studs, Pegs],
    naming: [StudNames, PegNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct Refined;
    name: "rigging.refined",
    entities: [Frame, Member, Stud, Peg],
    relations: [Note],
    indexes: [Lengths],
    actions: [Annotate],
    producers: [Layout, Lift],
    queries: [Studs, Pegs],
    naming: [StudNames, PegNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Change {
    Retire,
    Revive,
    Move,
}

#[test]
fn an_authored_link_survives_discovery_of_a_later_stage_retirement() {
    authored(Change::Retire);
}

#[test]
fn a_stage_footprint_allows_a_later_stage_retirement_to_restore_a_linked_row() {
    refined(Change::Retire);
}

#[test]
fn a_retired_name_can_revive_before_the_linked_stud_leaves() {
    authored(Change::Revive);
}

#[test]
fn a_stage_footprint_preserves_the_link_across_a_retired_name_miss() {
    refined(Change::Revive);
}

#[test]
fn an_empty_earlier_probe_can_fill_before_the_linked_stud_leaves() {
    authored(Change::Move);
}

#[test]
fn a_stage_footprint_preserves_the_link_across_an_empty_earlier_probe() {
    refined(Change::Move);
}

fn authored(change: Change) {
    check::<Authored, Raise>(
        Home::builder(RamMedia::new(&RamDisk::new()), config()),
        change,
    );
}

fn refined(change: Change) {
    let builder = Home::<Refined>::builder(RamMedia::new(&RamDisk::new()), config())
        .stage_footprint::<Lift>(1, |rank| Footprint::Keys(vec![rank]).into());
    check::<Refined, Lift>(builder, change);
}

fn check<P, W>(builder: HomeBuilder<P>, change: Change)
where
    W: WorthProducer<Output = u64> + Emits<Peg>,
    P: WorthProgram
        + Declares<Entity, Member>
        + Declares<Entity, Frame>
        + Declares<Entity, Stud>
        + Declares<Action, Annotate>
        + Declares<Relation, Note>
        + Declares<Producer, Layout>
        + Declares<Producer, W>
        + Declares<Query, Studs>
        + Declares<Query, Pegs>,
{
    let name = Arc::new(OnceLock::new());
    let trigger = Arc::new(OnceLock::new());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (peg, stud, attempts) = (name.clone(), trigger.clone(), seen.clone());
    let home = builder
        .footprint(Member::POSITION, |rank| Footprint::Keys(vec![rank]))
        .produce_rows::<Layout, Member>(move |r, id, rows| {
            let frame = r.field(id, Member::FRAME)?;
            let rank = r.field(id, Member::POSITION)?;
            let at = r.field(id, Member::BIAS)?;
            if at != 0 {
                let keep = match change {
                    Change::Retire => retired(r, peg.get().copied())?.unwrap(),
                    Change::Revive => matches!(
                        r.resolve_name(*peg.get().unwrap(), NameSelection::Exact)?,
                        ResolvedName::Exact(_)
                    ),
                    Change::Move => {
                        let probe = IndexProbe::Predecessor {
                            key: vec![Value::UInt(at)],
                            lower: Some(vec![Value::UInt(at)]),
                            inclusive: true,
                        };
                        !r.probe_earlier::<Lengths>(frame, &probe)?.is_empty()
                    }
                };
                attempts.lock().unwrap().push(keep);
                if !keep {
                    return Ok(rank);
                }
            }
            let plan = r.field(id, Member::PLAN)?;
            lay::<_, StudNames, _>(rows, plan.as_str(), |key, length| Stud {
                frame,
                key: text(key),
                length,
            })?;
            Ok(rank)
        })
        .produce_rows::<W, Member>(move |r, id, rows| {
            if r.field(id, Member::POSITION)? == 0 {
                let frame = r.field(id, Member::FRAME)?;
                let plan = if r.field(id, Member::PEGS)?.as_str().is_empty() {
                    "n:3=n0"
                } else {
                    match (change, r.field(*stud.get().unwrap(), Stud::LENGTH)?) {
                        (Change::Retire, 2) | (Change::Revive, 1) => "n:3!",
                        (Change::Move, 2) => "n:4=n0",
                        _ => "n:3=n0",
                    }
                };
                lay::<_, PegNames, _>(rows, plan, |key, length| Peg {
                    frame,
                    key: text(key),
                    length,
                })?;
            }
            Ok(0)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let ((frame, first, second), _) = s
        .act::<Annotate, _>(Run::Fresh, who, None, |d| {
            let frame = d.insert(Frame { revision: 0 })?;
            let member = |position, plan| Member {
                frame,
                position,
                plan: text(plan),
                pegs: text(""),
                host: None,
                after: None,
                bias: 0,
            };
            Ok((
                frame,
                d.insert(member(0, "t:1=t0"))?,
                d.insert(member(1, "s:3=s0"))?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let studs = pin.query(Studs).unwrap();
    trigger.set(studs.rows()[0].id().unwrap()).unwrap();
    let linked = studs.rows()[1].id().unwrap();
    let n = pin.query(Pegs).unwrap().rows()[0].id().unwrap();
    name.set(pin.name_of(n.id()).unwrap().unwrap()).unwrap();
    // Subscribe the peg writer to t, so the layout change wakes it.
    s.act::<Annotate, _>(Run::Fresh, who, None, |d| {
        d.set(first, Member::PEGS, text("watch"))?;
        if change == Change::Move {
            d.set(second, Member::BIAS, 3)?;
        }
        d.relate::<Note>(frame, linked)
    })
    .and_then(Acted::executed)
    .unwrap();
    let links = || {
        s.pin()
            .unwrap()
            .neighbors::<Note>(frame, 2)
            .unwrap()
            .rows()
            .map(|row| row.id().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(links(), [linked]);
    if change == Change::Revive {
        assert!(matches!(
            s.pin()
                .unwrap()
                .resolve_name(*name.get().unwrap(), NameSelection::Exact)
                .unwrap(),
            ResolvedName::Retired { .. }
        ));
    }
    seen.lock().unwrap().clear();
    s.act::<Annotate, _>(Run::Fresh, who, None, |d| {
        d.set(first, Member::PLAN, text("t:2=t0"))?;
        d.set(second, Member::BIAS, 4)
    })
    .and_then(Acted::executed)
    .unwrap();
    let attempts = seen.lock().unwrap();
    assert_eq!(attempts.first(), Some(&false));
    assert_eq!(attempts.last(), Some(&true));
    let restored = s.pin().unwrap().query(Studs).unwrap().rows()[1]
        .id()
        .unwrap();
    assert_eq!((restored, links()), (linked, vec![linked]));
}
