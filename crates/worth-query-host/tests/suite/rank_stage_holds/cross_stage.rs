//! A layout can provisionally omit a stud until an earlier rank's peg
//! changes. Its identity and authored link must survive the boundary.
mod landing;

use super::*;
use crate::suite::fixture::{principal, OWNER};
use std::sync::OnceLock;
use worth_query_decl::{Action, Producer, Relation, WorthManagedIndex, WorthProgram};
use worth_query_host::{Acted, HomeBuilder, IndexProbe, Run, Value};

#[derive(WorthSchema)]
#[worth(relation = "rigging.note", from = Frame, to = Stud, on_delete = detach)]
pub struct Note;

#[derive(WorthSchema)]
#[worth(relation = "rigging.anchor", from = Frame, to = Stud, on_delete = block)]
pub struct Anchor;

/// An authored link whose two ends are both emitted, by any two layouts.
#[derive(WorthSchema)]
#[worth(relation = "rigging.tie", from = Stud, to = Stud, on_delete = detach, cross_context)]
pub struct Tie;

#[derive(WorthManagedIndex)]
#[worth(index = "rigging.lengths", on = Peg, ordered(length))]
pub struct Lengths;

#[derive(WorthAction)]
#[worth(action = "rigging.annotate", writes(Frame, Member, Note, Anchor))]
pub struct Annotate {}

#[derive(WorthAction)]
#[worth(action = "rigging.fasten", writes(Member, Tie))]
pub struct Fasten {}

const REVIEW: worth_query_decl::QuorumExpr = worth_query_decl::QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: worth_query_host::Ability::Approve,
    distinct_from_authors: true,
};

#[derive(WorthAction)]
#[worth(action = "rigging.sign", writes(Frame), quorum = REVIEW)]
pub struct Sign {}

#[derive(WorthProducer)]
#[worth(producer = "rigging.lift", evaluation = fresh, output = u64,
        reads(Member, Stud, Peg), required, emits(Peg), rank = Member::POSITION,
        owner = Member::FRAME, footprint = Layout)]
pub struct Lift;

worth_program! {
    pub struct Authored;
    name: "rigging.authored",
    entities: [Frame, Member, Stud, Peg],
    relations: [Note, Anchor, Tie],
    indexes: [Lengths],
    actions: [Annotate, Fasten, Sign],
    producers: [Layout, Raise],
    queries: [Studs, Pegs],
    naming: [StudNames, PegNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct Refined;
    name: "rigging.refined",
    entities: [Frame, Member, Stud, Peg],
    relations: [Note, Anchor],
    indexes: [Lengths],
    actions: [Annotate],
    producers: [Layout, Lift],
    queries: [Studs, Pegs],
    naming: [StudNames, PegNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(WorthManagedIndex)]
#[worth(index = "rigging.sizes", on = Tag, ordered(length))]
pub struct Sizes;

#[derive(WorthProducer)]
#[worth(producer = "rigging.scout", evaluation = fresh, output = u64,
        reads(Member, Tag), reads_earlier(Peg), required, emits(Tag), rank = Member::POSITION,
        owner = Member::FRAME)]
pub struct Scout;

#[derive(WorthProducer)]
#[worth(producer = "rigging.scouted_layout", evaluation = fresh, output = u64,
        reads(Member, Stud, Tag), uses(Scout), required, emits(Stud), rank = Member::POSITION,
        owner = Member::FRAME)]
pub struct ScoutedLayout;

#[derive(WorthProducer)]
#[worth(producer = "rigging.late_raise", evaluation = fresh, output = u64,
        reads(Member, Stud, Peg), required, emits(Peg), rank = Member::POSITION,
        owner = Member::FRAME)]
pub struct LateRaise;

#[derive(WorthProducer)]
#[worth(producer = "rigging.late_lift", evaluation = fresh, output = u64,
        reads(Member, Stud, Peg), required, emits(Peg), rank = Member::POSITION,
        owner = Member::FRAME, footprint = ScoutedLayout)]
pub struct LateLift;

worth_program! {
    pub struct Scouted;
    name: "rigging.scouted",
    entities: [Frame, Member, Stud, Peg, Tag],
    relations: [Note, Anchor],
    indexes: [Lengths, Sizes],
    actions: [Annotate],
    producers: [Scout, ScoutedLayout, LateRaise],
    queries: [Studs, Pegs],
    naming: [StudNames, PegNames, TagNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct ScoutedRefined;
    name: "rigging.scouted_refined",
    entities: [Frame, Member, Stud, Peg, Tag],
    relations: [Note, Anchor],
    indexes: [Lengths, Sizes],
    actions: [Annotate],
    producers: [Scout, ScoutedLayout, LateLift],
    queries: [Studs, Pegs],
    naming: [StudNames, PegNames, TagNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Change {
    Retire,
    Revive,
    Move,
    MoveUnnamed { block: bool },
    ScoutedMove,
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
fn an_unnamed_stud_keeps_its_id_and_note_across_a_probe_miss() {
    authored(Change::MoveUnnamed { block: false });
}

#[test]
fn an_unnamed_stud_with_a_blocking_link_can_return_after_a_probe_miss() {
    authored(Change::MoveUnnamed { block: true });
}

#[test]
fn a_stage_footprint_preserves_the_link_across_an_empty_earlier_probe() {
    refined(Change::Move);
}

#[test]
fn an_empty_probe_in_a_prerequisite_preserves_the_linked_stud() {
    let builder = Home::<Scouted>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<Scout, Member>(scout);
    check::<Scouted, ScoutedLayout, LateRaise>(builder, Change::ScoutedMove);
}

#[test]
fn a_stage_footprint_preserves_the_link_across_a_prerequisite_miss() {
    let builder = Home::<ScoutedRefined>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<Scout, Member>(scout)
        .stage_footprint::<LateLift>(1, |rank| Footprint::Keys(vec![rank]).into());
    check::<ScoutedRefined, ScoutedLayout, LateLift>(builder, Change::ScoutedMove);
}

fn scout(
    r: &mut ProducerReads<'_, '_, '_>,
    id: EntityRef<Member>,
    rows: &mut RowSet<Scout>,
) -> Result<u64, Unproduced> {
    let at = r.field(id, Member::BIAS)?;
    let frame = r.field(id, Member::FRAME)?;
    // The first layout wakes only after stage zero publishes its size.
    // A direct edit would hold the second scout behind that layout.
    if r.field(id, Member::POSITION)? == 0 {
        let plan = if at == 0 { "a:1=a0" } else { "a:2=a0" };
        lay::<_, TagNames, _>(rows, plan, |key, length| NewTag {
            key: text(key),
            length,
        })?;
        return Ok(0);
    }
    Ok(u64::from(at == 0 || has_peg(r, frame, at)?))
}

fn at_length(at: u64) -> IndexProbe {
    IndexProbe::Predecessor {
        key: vec![Value::UInt(at)],
        lower: Some(vec![Value::UInt(at)]),
        inclusive: true,
    }
}

fn has_peg(
    r: &mut ProducerReads<'_, '_, '_>,
    frame: EntityRef<Frame>,
    at: u64,
) -> Result<bool, Unproduced> {
    Ok(!r
        .probe_earlier::<Lengths>(frame, &at_length(at))?
        .is_empty())
}

fn authored(change: Change) {
    check::<Authored, Layout, Raise>(
        Home::builder(RamMedia::new(&RamDisk::new()), config()),
        change,
    );
}

fn refined(change: Change) {
    let builder = Home::<Refined>::builder(RamMedia::new(&RamDisk::new()), config())
        .stage_footprint::<Lift>(1, |rank| Footprint::Keys(vec![rank]).into());
    check::<Refined, Layout, Lift>(builder, change);
}

fn check<P, L, W>(builder: HomeBuilder<P>, change: Change)
where
    L: WorthProducer<Output = u64> + Emits<Stud>,
    W: WorthProducer<Output = u64> + Emits<Peg>,
    P: WorthProgram
        + Declares<Entity, Member>
        + Declares<Entity, Frame>
        + Declares<Entity, Stud>
        + Declares<Action, Annotate>
        + Declares<Relation, Note>
        + Declares<Relation, Anchor>
        + Declares<Producer, L>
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
        .produce_rows::<L, Member>(move |r, id, rows| {
            let frame = r.field(id, Member::FRAME)?;
            let rank = r.field(id, Member::POSITION)?;
            if rank == 1 {
                // Only Scout sees the moving probe in the three-stage programs.
                let keep = match change {
                    Change::ScoutedMove => r.produced::<Scout, _>(id)?.unwrap() == 1,
                    _ if r.field(id, Member::BIAS)? == 0 => true,
                    Change::Retire => retired(r, peg.get().copied())?.unwrap(),
                    Change::Revive => matches!(
                        r.resolve_name(*peg.get().unwrap(), NameSelection::Exact)?,
                        ResolvedName::Exact(_)
                    ),
                    Change::Move | Change::MoveUnnamed { .. } => {
                        let at = r.field(id, Member::BIAS)?;
                        has_peg(r, frame, at)?
                    }
                };
                attempts.lock().unwrap().push(keep);
                if !keep {
                    return Ok(rank);
                }
            }
            let plan = r.field(id, Member::PLAN)?;
            let size = if change == Change::ScoutedMove && rank == 0 {
                let larger = !r.probe_owned::<Sizes>(frame, &at_length(2))?.is_empty();
                Some(if larger { 2 } else { 1 })
            } else {
                None
            };
            lay::<_, StudNames, _>(rows, plan.as_str(), |key, length| NewStud {
                key: text(key),
                length: size.unwrap_or(length),
            })?;
            Ok(rank)
        })
        .produce_rows::<W, Member>(move |r, id, rows| {
            if r.field(id, Member::POSITION)? == 0 {
                let plan = if r.field(id, Member::PEGS)?.as_str().is_empty() {
                    "n:3=n0"
                } else {
                    match (change, r.field(*stud.get().unwrap(), Stud::LENGTH)?) {
                        (Change::Retire, 2) | (Change::Revive, 1) => "n:3!",
                        (Change::Move | Change::MoveUnnamed { .. } | Change::ScoutedMove, 2) => {
                            "n:4=n0"
                        }
                        _ => "n:3=n0",
                    }
                };
                lay::<_, PegNames, _>(rows, plan, |key, length| NewPeg {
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
    let unnamed = matches!(change, Change::MoveUnnamed { .. });
    let block = matches!(change, Change::MoveUnnamed { block: true });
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
                d.insert(member(1, if unnamed { "s:3" } else { "s:3=s0" }))?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let studs = pin.query(Studs).unwrap();
    trigger.set(studs.rows()[0].id().unwrap()).unwrap();
    let linked = studs.rows()[1].id().unwrap();
    assert_eq!(pin.name_of(linked.id()).unwrap().is_none(), unnamed);
    let n = pin.query(Pegs).unwrap().rows()[0].id().unwrap();
    name.set(pin.name_of(n.id()).unwrap().unwrap()).unwrap();
    // Subscribe the peg writer to t, so the layout change wakes it.
    s.act::<Annotate, _>(Run::Fresh, who, None, |d| {
        d.set(first, Member::PEGS, text("watch"))?;
        if matches!(
            change,
            Change::Move | Change::MoveUnnamed { .. } | Change::ScoutedMove
        ) {
            d.set(second, Member::BIAS, 3)?;
        }
        if block {
            d.relate::<Anchor>(frame, linked)?;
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
        if change == Change::ScoutedMove {
            d.set(first, Member::BIAS, 1)?;
        } else {
            d.set(first, Member::PLAN, text("t:2=t0"))?;
        }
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
    if block {
        let pin = s.pin().unwrap();
        let anchors = pin.neighbors::<Anchor>(frame, 2).unwrap();
        assert_eq!(
            anchors
                .rows()
                .map(|row| row.id().unwrap())
                .collect::<Vec<_>>(),
            [linked]
        );
    }
}
