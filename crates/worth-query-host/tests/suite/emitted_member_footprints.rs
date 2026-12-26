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
use worth_id::EntityId;
use worth_query_decl::{
    worth_program, Action, BoundedString, BranchAuthorization, Declares, Emits, Entity, EntityRef,
    Footprint, Producer, Query, RebacPolicy, WorthAction, WorthNameDiscriminator, WorthNameRole,
    WorthNamingScheme, WorthProducer, WorthProgram, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Acted, Committed, Emit, Error, ExecutionRequestPolicy, Home, HomeBuilder, NamePlan, RamDisk,
    RamMedia, RowSet, Run, Session, Unproduced,
};

#[derive(WorthSchema)]
#[worth(entity = "framing.frame")]
pub struct Frame {
    pub revision: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "framing.member", disclosed_with = Frame)]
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

#[derive(WorthSchema)]
#[worth(entity = "framing.stud", disclosed_with = Frame)]
pub struct Stud {
    pub frame: EntityRef<Frame>,
    pub key: BoundedString<16>,
    pub length: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "framing.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace = "framing.side", role = Role)]
pub struct Side {
    pub index: u64,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "framing.stud_names", entity = Stud, role = Role, split(Side = Side))]
pub struct StudNames;

#[derive(WorthQuery)]
#[worth(query = "framing.studs", from = Stud, public, order_by(length))]
pub struct Studs;

#[derive(WorthProducer)]
#[worth(producer = "framing.layout", evaluation = fresh, output = u64, reads(Member, Stud),
        required, emits(Stud), rank = Member::POSITION, owner = Member::FRAME, stage = 0)]
pub struct Layout;

/// Reads only names, a stage after every stud settles.
#[derive(WorthProducer)]
#[worth(producer = "framing.trace", evaluation = fresh, output = u64, reads(Member, Stud),
        required, rank = Member::POSITION, owner = Member::FRAME, stage = 1)]
pub struct Trace;

#[derive(WorthAction)]
#[worth(action = "framing.build", writes(Frame, Member))]
pub struct Build {}

worth_program! {
    pub struct Framing;
    name: "framing.core",
    entities: [Frame, Member, Stud],
    actions: [Build],
    producers: [Layout, Trace],
    queries: [Studs],
    naming: [StudNames],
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
pub(super) fn lay<W>(
    rows: &mut RowSet<W>,
    frame: EntityRef<Frame>,
    plan: &str,
) -> Result<(), Unproduced>
where
    W: WorthProducer + Emits<Stud>,
{
    for entry in plan.split_whitespace() {
        let at = entry.find(['=', '<', '!']).unwrap_or(entry.len());
        let (stud, origin) = entry.split_at(at);
        let (key, length) = stud.split_once(':').unwrap();
        let row = Stud {
            frame,
            key: text(key),
            length: length.parse().unwrap(),
        };
        let slot = rows.put(key.as_bytes(), row)?;
        let name = if let Some(occurrence) = origin.strip_prefix('=') {
            NamePlan::birth::<StudNames>(occurrence.as_bytes())
        } else if let Some(parents) = origin.strip_prefix("<<") {
            let (keeper, absorbed) = parents.split_once('+').unwrap();
            NamePlan::merge_keeping(keeper.as_bytes(), &[absorbed.as_bytes()])
        } else if let Some((parent, side)) =
            origin.strip_prefix('<').and_then(|o| o.split_once('#'))
        {
            let side = Side {
                index: side.parse().unwrap(),
            };
            NamePlan::split::<StudNames, _>(parent.as_bytes(), Role::Side, side)
        } else if let Some(parents) = origin.strip_prefix('<') {
            let parents: Vec<_> = parents.split('+').map(str::as_bytes).collect();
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
pub(super) fn layout<W>(
    r: &mut worth_query_host::ProducerReads<'_, '_, '_>,
    id: EntityRef<Member>,
    rows: &mut RowSet<W>,
) -> Result<u64, Unproduced>
where
    W: WorthProducer + Emits<Stud>,
{
    let frame = r.field(id, Member::FRAME)?;
    lay(rows, frame, r.field(id, Member::PLAN)?.as_str())?;
    let mut total = r.field(id, Member::BIAS)?;
    if let Some(host) = r.field(id, Member::HOST)?
        && !r.field(id, Member::BLIND)?
        && r.exists(host)?
    {
        total += r.field(host, Stud::LENGTH)?;
    }
    if let Some(after) = r.field(id, Member::AFTER)? {
        total += r.produced::<Layout, _>(after)?.unwrap_or_default();
    }
    Ok(total)
}

/// A home whose members name their host as their footprint.
pub(super) fn builder(disk: &RamDisk) -> HomeBuilder<Framing> {
    builder_of(disk)
}

/// As [`builder`], for any program that lays out frames.
pub(super) fn builder_of<P: Framed>(disk: &RamDisk) -> HomeBuilder<P> {
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    Home::<P>::builder(RamMedia::new(disk), config().workers(policy)).footprint(
        Member::HOST,
        |host: Option<EntityRef<Stud>>| {
            Footprint::Keys(Vec::new()).referencing(host.map(|stud| stud.id()))
        },
    )
}

pub(super) fn open(disk: &RamDisk) -> Home<Framing> {
    let home = builder(disk).produce_rows::<Layout, Member>(layout);
    home.produce::<Trace, Member>(|_, _| Ok(0))
        .open()
        .unwrap()
        .0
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
    let ((frame, members), _) = s
        .act::<Build, _>(Run::Fresh, who, None, |d| {
            let frame = d.insert(Frame { revision: 0 })?;
            let mut members = Vec::new();
            for (position, plan) in (0..).zip(plans) {
                members.push(d.insert(member(frame, position, plan))?);
            }
            Ok((frame, members))
        })
        .and_then(Acted::executed)
        .unwrap();
    World {
        home,
        s,
        frame,
        members,
    }
}

pub(super) fn member(frame: EntityRef<Frame>, position: u64, plan: &str) -> Member {
    Member {
        frame,
        position,
        plan: text(plan),
        host: None,
        after: None,
        bias: 0,
        blind: false,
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
    pub(super) fn edit(&self, edits: &[(usize, Edit<'_>)]) -> Result<Committed, Error> {
        self.s
            .act::<Build, _>(Run::Fresh, self.s.principal(), None, |d| {
                for (at, edit) in edits {
                    let id = self.members[*at];
                    match edit {
                        Edit::Plan(plan) => d.set(id, Member::PLAN, text(plan))?,
                        Edit::Host(host) => d.set(id, Member::HOST, *host)?,
                        Edit::Bias(bias) => d.set(id, Member::BIAS, *bias)?,
                        Edit::Blind(blind) => d.set(id, Member::BLIND, *blind)?,
                    }
                }
                Ok(())
            })
            .and_then(Acted::executed)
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
        pin.produced::<Layout, _>(self.members[at])
            .unwrap()
            .unwrap()
    }

    pub(super) fn live(&self) -> Vec<EntityId> {
        let pin = self.s.pin().unwrap();
        let page = pin.query(Studs).unwrap();
        page.rows().iter().map(|r| r.id().unwrap().id()).collect()
    }
}
mod causes;
