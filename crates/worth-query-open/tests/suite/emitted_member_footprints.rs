//! A frame's members are ranked by position. Each member's layout emits
//! the studs its plan lists and may host on one stud by id. The host is
//! the member's footprint: it names an emitted row, which scheduling
//! resolves to the member that currently publishes it.
//!
//! A plan lists `key:length=occurrence` entries. The occurrence births or
//! restores the stud's name, so one stud can leave a member and land on
//! another. `key:length<parent#side` splits a stud of the same plan,
//! `key:length<a+b` merges, `key:length<<keeper+absorbed` keeps the
//! keeper's name and `key:length!` retires.
mod hand_downs;
mod lineage;
mod partitions;
mod refined;
mod reopen;
mod transitions;

use super::fixture::{config, principal, OWNER};
use crate::suite::fixture::PlanKey;
use worth_id::EntityId;
use worth_query_decl::lowering::{
    Action, Declares, Entity, Footprint, NoRefusal, Producer, Query, WorthProducer,
};
use worth_query_decl::{
    advanced_naming::WorthNameDiscriminator, advanced_naming::WorthNameRole,
    advanced_naming::WorthNamingScheme, lowering::Emits, worth_program, BoundedString,
    BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthBinaryValue, WorthEntity,
    WorthProducer, WorthProgram,
};
use worth_query_host::{Draft, Error, Home, InstalledAction, Session};
use worth_query_open::{
    advanced_naming::NamePlan, ExecutionRequestPolicy, HomeBuilder, ProducerStop, RamDisk,
    RamMedia, RowSet, Unproduced,
};

#[derive(WorthEntity)]
#[worth(name = "framing.frame")]
pub struct Frame {
    pub revision: u64,
}

#[derive(WorthEntity)]
#[worth(name = "framing.member", disclosed_with = Frame)]
pub struct Member {
    pub frame: EntityRef<Frame>,
    pub position: u64,
    pub plan: BoundedString<128>,
    #[worth(weak_ref = "host may disappear during regeneration")]
    pub host: Option<EntityRef<Stud>>,
    #[worth(weak_ref = "prior member may be removed")]
    pub after: Option<EntityRef<Member>>,
    pub bias: u64,
    /// A blind member names its host but never reads it.
    pub blind: bool,
}

#[derive(WorthEntity)]
#[worth(name = "framing.stud", disclosed_with = Frame, via=frame, local_key=PlanKey)]
pub struct Stud {
    pub frame: EntityRef<Frame>,
    pub key: BoundedString<16>,
    pub length: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "framing.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "framing.side", role = Role)]
pub struct Side {
    pub index: u64,
}

#[derive(WorthNamingScheme)]
#[worth(name = "framing.stud_names", entity = Stud, role = Role, split(Side = Side))]
pub struct StudNames;

#[worth_query_decl::listing(name = "framing.studs", from = Stud, public, order_by(length))]
pub struct Studs;

#[derive(WorthProducer)]
#[worth(names(StudNames), name = "framing.layout", subject = Member, output = u64, emits(Stud), uses_earlier(Layout), rank = Member::POSITION, owner = Member::FRAME, reads(Member::{AFTER, BIAS, BLIND, HOST, PLAN}, Stud::LENGTH))]
pub struct Layout;

/// Reads only names, a stage after every stud settles.
#[derive(WorthProducer)]
#[worth(names(StudNames), name = "framing.trace", subject = Member, output = u64, rank = Member::POSITION, owner = Member::FRAME, reads(Member::{HOST, BIAS}, Stud::LENGTH))]
pub struct Trace;

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "framing.op")]
#[repr(u8)]
pub enum FrameOp {
    InsertFrame {
        revision: u64,
    } = 1,
    SeedFrame {
        plans: Vec<BoundedString<128>>,
    } = 2,
    SetPlan {
        member: EntityRef<Member>,
        plan: BoundedString<128>,
    } = 3,
    SetHost {
        member: EntityRef<Member>,
        host: Option<EntityRef<Stud>>,
    } = 4,
    SetAfter {
        member: EntityRef<Member>,
        after: Option<EntityRef<Member>>,
    } = 5,
    SetBias {
        member: EntityRef<Member>,
        bias: u64,
    } = 6,
    SetBlind {
        member: EntityRef<Member>,
        blind: bool,
    } = 7,
    SetPosition {
        member: EntityRef<Member>,
        position: u64,
    } = 8,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.frame_out",version=1,life=owner)]
pub struct FrameOut {
    pub frames: worth_query_decl::BoundedVec<EntityRef<Frame>, 4096>,
    pub members: worth_query_decl::BoundedVec<EntityRef<Member>, 4096>,
}

#[derive(WorthAction)]
#[worth(name = "framing.build", writes(Frame, Member))]
pub struct Build {
    pub ops: worth_query_decl::BoundedVec<FrameOp, 4096>,
}

impl<P: Framed> InstalledAction<P> for Build {
    type Made = FrameOut;
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = FrameOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                FrameOp::InsertFrame { revision } => {
                    out.frames.try_push(d.insert(Frame { revision })?)?;
                }
                FrameOp::SeedFrame { plans } => {
                    let frame = d.insert(Frame { revision: 0 })?;
                    out.frames.try_push(frame)?;
                    for (position, plan) in (0u64..).zip(plans) {
                        out.members.try_push(d.insert(Member {
                            frame,
                            position,
                            plan,
                            host: None,
                            after: None,
                            bias: 0,
                            blind: false,
                        })?)?;
                    }
                }
                FrameOp::SetPlan { member, plan } => d.set(member, Member::PLAN, plan)?,
                FrameOp::SetHost { member, host } => d.set(member, Member::HOST, host)?,
                FrameOp::SetAfter { member, after } => d.set(member, Member::AFTER, after)?,
                FrameOp::SetBias { member, bias } => d.set(member, Member::BIAS, bias)?,
                FrameOp::SetBlind { member, blind } => d.set(member, Member::BLIND, blind)?,
                FrameOp::SetPosition { member, position } => {
                    d.set(member, Member::POSITION, position)?
                }
            }
        }
        Ok(out)
    }
}

worth_program! {
    pub struct Framing;
    name: "framing.core",



    declare: [Frame, Member, Stud, Layout, Trace, Build, StudNames, Studs],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A program that lays out frames, with or without other declarations.
pub(super) trait Framed:
    WorthProgram
    + Declares<Entity, Frame>
    + Declares<Entity, Member>
    + Declares<Entity, Stud>
    + Declares<Action, Build>
    + Declares<Producer, Layout>
    + Declares<Producer, Trace>
    + Declares<Query, Studs>
{
}

impl<P> Framed for P where
    P: WorthProgram
        + Declares<Entity, Frame>
        + Declares<Entity, Member>
        + Declares<Entity, Stud>
        + Declares<Action, Build>
        + Declares<Producer, Layout>
        + Declares<Producer, Trace>
        + Declares<Query, Studs>
{
}

pub(super) fn text<const N: usize>(value: &str) -> BoundedString<N> {
    BoundedString::new(value).unwrap()
}

/// Emit `plan` for a member of `frame`.
pub(super) fn lay<W>(rows: &mut RowSet<W>, plan: &str) -> Result<(), ProducerStop>
where
    W: WorthProducer + Emits<Stud>,
{
    for entry in plan.split_whitespace() {
        let at = entry.find(['=', '<', '!']).unwrap_or(entry.len());
        let (stud, origin) = entry.split_at(at);
        let (key, length) = stud.split_once(':').unwrap();
        let row = NewStud {
            key: text(key),
            length: length.parse().unwrap(),
        };
        let slot = rows.put(PlanKey::word(key), row)?;
        let name = if let Some(occurrence) = origin.strip_prefix('=') {
            NamePlan::birth::<StudNames>(&PlanKey::word(occurrence))
        } else if let Some(parents) = origin.strip_prefix("<<") {
            let (keeper, absorbed) = parents.split_once('+').unwrap();
            NamePlan::merge_keeping(PlanKey::word(keeper), &[PlanKey::word(absorbed)])
        } else if let Some((parent, side)) =
            origin.strip_prefix('<').and_then(|o| o.split_once('#'))
        {
            let side = Side {
                index: side.parse().unwrap(),
            };
            NamePlan::split::<StudNames, _>(PlanKey::word(parent), Role::Side, side)
        } else if let Some(parents) = origin.strip_prefix('<') {
            let parents: Vec<_> = parents.split('+').map(PlanKey::word).collect();
            NamePlan::merge(&parents)
        } else if origin == "!" {
            NamePlan::retire()
        } else {
            continue;
        };
        rows.name(slot, name)?;
    }
    Ok(())
}

/// A member's output: its bias, the hosted stud's length while it stands,
/// and the output of the member it follows.
pub(super) fn layout(
    r: &mut worth_query_open::ProducerReads<'_, Layout>,
    id: EntityRef<Member>,
    rows: &mut RowSet<Layout>,
) -> Result<u64, Unproduced<NoRefusal>> {
    lay(rows, r.read_field(id, Member::PLAN)?.as_str())?;
    let mut total = r.read_field(id, Member::BIAS)?;
    if let Some(host) = r.read_field(id, Member::HOST)?
        && !r.read_field(id, Member::BLIND)?
        && r.exists(host)?
    {
        total += r.read_field(host, Stud::LENGTH)?;
    }
    if let Some(after) = r.read_field(id, Member::AFTER)? {
        total += r.earlier().output::<Layout>(after)?.unwrap_or_default();
    }
    Ok(total)
}

/// A home whose members name their host as their footprint.
pub(super) fn builder(disk: &RamDisk) -> HomeBuilder<Framing> {
    builder_of(disk)
}

/// As [`builder`], for any program that lays out frames.
pub(super) fn builder_of<P: Framed>(disk: &RamDisk) -> HomeBuilder<P>
where
    P::Parts: worth_query_open::InstallParts<P>,
{
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    worth_query_open::HomeBuilder::<P>::new(RamMedia::new(disk), config().workers(policy))
        .bind_footprint(Member::HOST, 1, |host: Option<EntityRef<Stud>>| {
            Footprint::Keys(Vec::new()).referencing(host.map(|stud| stud.id()))
        })
}

pub(super) fn open(disk: &RamDisk) -> Home<Framing> {
    let home = builder(disk).bind_row_producer::<Layout>(layout);
    home.bind_producer::<Trace>(|_, _| Ok(0)).open().unwrap().0
}

pub(super) struct World<P: Framed = Framing> {
    pub(super) home: Home<P>,
    pub(super) s: Session<P>,
    pub(super) frame: EntityRef<Frame>,
    pub(super) members: Vec<EntityRef<Member>>,
}

/// One frame with a member at each position, laying out `plans`.
pub(super) fn setup(disk: &RamDisk, plans: &[&str]) -> World {
    setup_in(open(disk), plans)
}

pub(super) fn setup_in<P: Framed>(home: Home<P>, plans: &[&str]) -> World<P> {
    let who = principal(&home, "framer", OWNER);
    let s = home.session(who).unwrap();
    let out = s
        .act(Build {
            ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SeedFrame {
                plans: plans.iter().map(|p| text(p)).collect(),
            }])
            .unwrap(),
        })
        .unwrap();
    World {
        home,
        s,
        frame: out.frames[0],
        members: out.members.into_iter().collect(),
    }
}

/// An edit of one member.
pub(super) enum Edit<'a> {
    Plan(&'a str),
    Host(Option<EntityRef<Stud>>),
    Bias(u64),
    Blind(bool),
}

impl<P: Framed> World<P> {
    /// Apply `edits` in one commit.
    pub(super) fn edit(
        &self,
        edits: &[(usize, Edit<'_>)],
    ) -> Result<worth_query_host::Receipt, Error> {
        let ops = edits
            .iter()
            .map(|(at, edit)| {
                let member = self.members[*at];
                match edit {
                    Edit::Plan(plan) => FrameOp::SetPlan {
                        member,
                        plan: text(plan),
                    },
                    Edit::Host(host) => FrameOp::SetHost {
                        member,
                        host: *host,
                    },
                    Edit::Bias(bias) => FrameOp::SetBias {
                        member,
                        bias: *bias,
                    },
                    Edit::Blind(blind) => FrameOp::SetBlind {
                        member,
                        blind: *blind,
                    },
                }
            })
            .collect();
        self.s
            .observe_publication(|session| {
                session.act(Build {
                    ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
                })
            })
            .map_err(worth_query_host::Error::from)
            .map(|(made, receipt)| (made, receipt.unwrap()))
            .map(|(_, receipt)| receipt)
    }

    /// The live stud keyed `key`.
    pub(super) fn stud(&self, key: &str) -> EntityRef<Stud> {
        let pin = self.s.pin().unwrap();
        let page = pin.query(Studs).unwrap();
        let mut ids = page.rows().iter().map(|r| r.id().unwrap());
        ids.find(|&id| pin.row(id).unwrap().key.as_str() == key)
            .unwrap()
    }

    pub(super) fn output(&self, at: usize) -> u64 {
        let pin = self.s.pin().unwrap();
        pin.output::<Layout>(self.members[at]).unwrap().unwrap()
    }

    pub(super) fn live(&self) -> Vec<EntityId> {
        let pin = self.s.pin().unwrap();
        let page = pin.query(Studs).unwrap();
        page.rows().iter().map(|r| r.id().unwrap().id()).collect()
    }
}
mod causes;
