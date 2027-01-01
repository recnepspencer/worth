//! A layout can provisionally omit a stud until an earlier rank's peg
//! changes. Its identity and authored link must survive the boundary.
mod claim_transfer;
mod landing;
mod quint_traces;
mod ranked_targets;

use super::*;
use crate::suite::fixture::{principal, OWNER};
use std::sync::OnceLock;
use worth_query_decl::lowering::{Action, NoRefusal, Producer, Relation};
use worth_query_decl::{WorthIndex, WorthProgram};
use worth_query_host::SnapshotRead;
use worth_query_open::{HomeBuilder, ProducerStop};

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "rigging.note", from = Frame, to = Stud, on_delete = detach)]
pub struct Note;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "rigging.anchor", from = Frame, to = Stud, on_delete = block)]
pub struct Anchor;

/// An authored link whose two ends are both emitted, by any two layouts.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "rigging.tie", from = Stud, to = Stud, on_delete = detach, cross_context)]
pub struct Tie;

#[derive(WorthIndex)]
#[worth(name = "rigging.lengths", on = Peg, ordered(length))]
pub struct Lengths;

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "rigging.annotate_op")]
#[repr(u8)]
pub enum AnnotateOp {
    InsertFrame {
        revision: u64,
    } = 1,
    SeedFrameMembers {
        plans: Vec<(u64, BoundedString<64>)>,
    } = 2,
    SetFrameRevision {
        frame: EntityRef<Frame>,
        revision: u64,
    } = 3,
    DeleteFrame {
        frame: EntityRef<Frame>,
    } = 4,
    SetPlan {
        member: EntityRef<Member>,
        plan: BoundedString<64>,
    } = 5,
    SetPegs {
        member: EntityRef<Member>,
        pegs: BoundedString<64>,
    } = 6,
    SetBias {
        member: EntityRef<Member>,
        bias: u64,
    } = 7,
    RelateNote {
        frame: EntityRef<Frame>,
        stud: EntityRef<Stud>,
    } = 8,
    UnrelateNote {
        frame: EntityRef<Frame>,
        stud: EntityRef<Stud>,
    } = 9,
    RelateAnchor {
        frame: EntityRef<Frame>,
        stud: EntityRef<Stud>,
    } = 10,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.annotate_out",version=1,life=owner)]
pub struct AnnotateOut {
    pub frames: worth_query_decl::BoundedVec<EntityRef<Frame>, 4096>,
    pub members: worth_query_decl::BoundedVec<EntityRef<Member>, 4096>,
}

#[derive(worth_query_decl::WorthAction)]
#[worth(name = "rigging.annotate", writes(Frame, Member, Note, Anchor))]
pub struct Annotate {
    pub ops: worth_query_decl::BoundedVec<AnnotateOp, 4096>,
}

impl Annotate {
    pub fn one(op: AnnotateOp) -> Self {
        Self {
            ops: worth_query_decl::BoundedVec::new(vec![op]).unwrap(),
        }
    }
}

impl<P> worth_query_host::InstalledAction<P> for Annotate
where
    P: worth_query_decl::lowering::ProgramScope
        + Declares<Entity, Frame>
        + Declares<Entity, Member>
        + Declares<Entity, Stud>
        + Declares<Relation, Note>
        + Declares<Relation, Anchor>
        + Declares<Action, Annotate>,
{
    type Made = AnnotateOut;
    type Refusal = worth_query_host::Error;

    fn apply(
        d: &mut worth_query_host::Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = AnnotateOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                AnnotateOp::InsertFrame { revision } => {
                    out.frames.try_push(d.insert(Frame { revision })?)?;
                }
                AnnotateOp::SeedFrameMembers { plans } => {
                    let frame = d.insert(Frame { revision: 0 })?;
                    out.frames.try_push(frame)?;
                    for (position, plan) in plans {
                        out.members.try_push(d.insert(Member {
                            frame,
                            position,
                            plan,
                            pegs: text(""),
                            host: None,
                            after: None,
                            bias: 0,
                        })?)?;
                    }
                }
                AnnotateOp::SetFrameRevision { frame, revision } => {
                    d.set(frame, Frame::REVISION, revision)?
                }
                AnnotateOp::DeleteFrame { frame } => d.delete(frame)?,
                AnnotateOp::SetPlan { member, plan } => d.set(member, Member::PLAN, plan)?,
                AnnotateOp::SetPegs { member, pegs } => d.set(member, Member::PEGS, pegs)?,
                AnnotateOp::SetBias { member, bias } => d.set(member, Member::BIAS, bias)?,
                AnnotateOp::RelateNote { frame, stud } => d.relate::<Note>(frame, stud)?,
                AnnotateOp::UnrelateNote { frame, stud } => d.unrelate::<Note>(frame, stud)?,
                AnnotateOp::RelateAnchor { frame, stud } => d.relate::<Anchor>(frame, stud)?,
            }
        }
        Ok(out)
    }
}

#[derive(worth_query_decl::WorthAction)]
#[worth(name = "rigging.fasten", writes(Member, Tie))]
pub struct Fasten {
    pub first: EntityRef<Member>,
    pub near: Option<EntityRef<Member>>,
    pub last: EntityRef<Member>,
    pub last_plan: BoundedString<64>,
    pub a: EntityRef<Stud>,
    pub z: EntityRef<Stud>,
}

impl worth_query_host::InstalledAction<Authored> for Fasten {
    type Made = ();
    type Refusal = worth_query_host::Error;

    fn apply(
        d: &mut worth_query_host::Draft<'_, Authored, Self>,
        input: Self,
        _resources: &<Authored as worth_query_decl::lowering::ProgramScope>::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        d.set(input.first, Member::PLAN, text("t:2"))?;
        if let Some(near) = input.near {
            d.set(near, Member::PLAN, text("a:1|"))?;
        }
        d.set(input.last, Member::PLAN, input.last_plan)?;
        d.relate::<Tie>(input.a, input.z)
    }
}

const REVIEW: worth_query_decl::QuorumExpr = worth_query_decl::QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: worth_query_decl::Ability::Approve,
    distinct_from_authors: true,
};

#[derive(worth_query_decl::WorthAction)]
#[worth(name = "rigging.sign", subject = frame, writes(Frame), branch_quorum = REVIEW)]
pub struct Sign {
    pub frame: EntityRef<Frame>,
    pub delete: EntityRef<Frame>,
}

impl worth_query_host::InstalledAction<Authored> for Sign {
    type Made = ();
    type Refusal = worth_query_host::Error;

    fn apply(
        d: &mut worth_query_host::Draft<'_, Authored, Self>,
        input: Self,
        _resources: &<Authored as worth_query_decl::lowering::ProgramScope>::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        d.delete(input.delete)
    }
}

#[derive(WorthProducer)]
#[worth(names(PegNames), name = "rigging.layout", subject = Member, output = u64, emits(Stud), rank = Member::POSITION, owner = Member::FRAME, reads(Member::{BIAS, FRAME, PLAN, POSITION}, Stud::LENGTH), reads_earlier(Peg::LENGTH), probes_earlier(Lengths))]
pub struct Layout;

#[derive(WorthProducer)]
#[worth(name = "rigging.lift", subject = Member, output = u64, emits(Peg), rank = Member::POSITION, owner = Member::FRAME, footprint = Layout, reads(Member::{BIAS, FRAME, PEGS, PLAN, POSITION}, Stud::LENGTH, Peg::FRAME))]
pub struct Lift;

worth_program! {
    pub struct Authored;
    name: "rigging.authored",




    declare: [Lengths, Frame, Member, Stud, Peg, Layout, Raise, Annotate, Fasten, Sign, StudNames, PegNames, Studs, Pegs, Note, Anchor, Tie],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct Refined;
    name: "rigging.refined",




    declare: [Lengths, Frame, Member, Stud, Peg, Layout, Lift, Annotate, StudNames, PegNames, Studs, Pegs, Note, Anchor],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(WorthIndex)]
#[worth(name = "rigging.sizes", on = Tag, ordered(length))]
pub struct Sizes;

#[derive(WorthProducer)]
#[worth(name = "rigging.scout", subject = Member, output = u64, emits(Tag), rank = Member::POSITION, owner = Member::FRAME, reads(Member::{BIAS, FRAME, POSITION}, Tag::FRAME), reads_earlier(Peg::FRAME), probes_earlier(Lengths))]
pub struct Scout;

#[derive(WorthProducer)]
#[worth(name = "rigging.scouted_layout", subject = Member, output = u64, uses(Scout), emits(Stud), rank = Member::POSITION, owner = Member::FRAME, reads(Member::{BIAS, FRAME, PLAN, POSITION}, Stud::LENGTH, Tag::FRAME), probes(Sizes))]
pub struct ScoutedLayout;

#[derive(WorthProducer)]
#[worth(name = "rigging.late_raise", subject = Member, output = u64, emits(Peg), rank = Member::POSITION, owner = Member::FRAME, reads(Member::{BIAS, FRAME, PEGS, PLAN, POSITION}, Stud::LENGTH, Peg::FRAME))]
pub struct LateRaise;

#[derive(WorthProducer)]
#[worth(name = "rigging.late_lift", subject = Member, output = u64, emits(Peg), rank = Member::POSITION, owner = Member::FRAME, footprint = ScoutedLayout, reads(Member::{BIAS, FRAME, PEGS, PLAN, POSITION}, Stud::LENGTH, Peg::FRAME))]
pub struct LateLift;

worth_program! {
    pub struct Scouted;
    name: "rigging.scouted",




    declare: [Lengths, Sizes, Frame, Member, Stud, Peg, Tag, Scout, ScoutedLayout, LateRaise, Annotate, StudNames, PegNames, TagNames, Studs, Pegs, Note, Anchor],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct ScoutedRefined;
    name: "rigging.scouted_refined",




    declare: [Lengths, Sizes, Frame, Member, Stud, Peg, Tag, Scout, ScoutedLayout, LateLift, Annotate, StudNames, PegNames, TagNames, Studs, Pegs, Note, Anchor],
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
    let builder =
        worth_query_open::HomeBuilder::<Scouted>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_row_producer::<Scout>(scout);
    check::<Scouted, ScoutedLayout, LateRaise>(builder, Change::ScoutedMove);
}

#[test]
fn a_stage_footprint_preserves_the_link_across_a_prerequisite_miss() {
    let builder = worth_query_open::HomeBuilder::<ScoutedRefined>::new(
        RamMedia::new(&RamDisk::new()),
        config(),
    )
    .bind_row_producer::<Scout>(scout)
    .bind_stage_footprint::<LateLift>(1, |rank| Footprint::Keys(vec![rank]).into());
    check::<ScoutedRefined, ScoutedLayout, LateLift>(builder, Change::ScoutedMove);
}

fn scout(
    r: &mut ProducerReads<'_, Scout>,
    id: EntityRef<Member>,
    rows: &mut RowSet<Scout>,
) -> Result<u64, Unproduced<NoRefusal>> {
    let at = r.read_field(id, Member::BIAS)?;
    let frame = r.read_field(id, Member::FRAME)?;
    // The first layout wakes only after stage zero publishes its size.
    // A direct edit would hold the second scout behind that layout.
    if r.read_field(id, Member::POSITION)? == 0 {
        let plan = if at == 0 { "a:1=a0" } else { "a:2=a0" };
        lay::<_, TagNames, _>(rows, plan, |key, length| NewTag {
            key: text(key),
            length,
        })?;
        return Ok(0);
    }
    Ok(u64::from(at == 0 || has_peg(r, frame, at)?))
}

fn at_length(at: u64) -> worth_query_host::OrderedProbe<u64> {
    worth_query_host::OrderedProbe::Exact(at)
}

fn has_peg<
    C: worth_query_decl::lowering::Ranked + worth_query_decl::lowering::ProbesEarlier<Lengths>,
>(
    r: &mut ProducerReads<'_, C>,
    frame: EntityRef<Frame>,
    at: u64,
) -> Result<bool, ProducerStop> {
    Ok(!r
        .earlier()
        .probe::<Lengths>(frame, at_length(at))?
        .is_empty())
}

fn authored(change: Change) {
    check::<Authored, Layout, Raise>(
        worth_query_open::HomeBuilder::new(RamMedia::new(&RamDisk::new()), config()),
        change,
    );
}

fn refined(change: Change) {
    let builder =
        worth_query_open::HomeBuilder::<Refined>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_stage_footprint::<Lift>(1, |rank| Footprint::Keys(vec![rank]).into());
    check::<Refined, Layout, Lift>(builder, change);
}

use placement::check;

mod placement;
