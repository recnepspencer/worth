//! A reader may provisionally omit a stud while an earlier rank's peg
//! name is live. Its authored link must survive the reader's boundary.
use super::*;
use crate::suite::fixture::{principal, OWNER};
use std::sync::OnceLock;
use worth_query_decl::{Action, Producer, Relation, WorthProgram};
use worth_query_host::{Acted, HomeBuilder, Run};

#[derive(WorthSchema)]
#[worth(relation = "rigging.note", from = Frame, to = Stud, on_delete = detach)]
pub struct Note;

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
    actions: [Annotate],
    producers: [Layout, Lift],
    queries: [Studs, Pegs],
    naming: [StudNames, PegNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn an_authored_link_survives_discovery_of_a_later_stage_retirement() {
    check::<Authored, Raise>(Home::builder(RamMedia::new(&RamDisk::new()), config()));
}

#[test]
fn a_stage_footprint_allows_a_later_stage_retirement_to_restore_a_linked_row() {
    let builder = Home::<Refined>::builder(RamMedia::new(&RamDisk::new()), config())
        .stage_footprint::<Lift>(1, |rank| Footprint::Keys(vec![rank]).into());
    check::<Refined, Lift>(builder);
}

fn check<P, W>(builder: HomeBuilder<P>)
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
            if r.field(id, Member::BIAS)? != 0 {
                let gone = retired(r, peg.get().copied())?.unwrap();
                attempts.lock().unwrap().push(gone);
                if !gone {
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
                let retire = !r.field(id, Member::PEGS)?.as_str().is_empty()
                    && r.field(*stud.get().unwrap(), Stud::LENGTH)? == 2;
                let plan = if retire { "n:3!" } else { "n:3=n0" };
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
    s.act::<Annotate, _>(Run::Fresh, who, None, |d| {
        d.set(first, Member::PLAN, text("t:2=t0"))?;
        d.set(second, Member::BIAS, 1)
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
