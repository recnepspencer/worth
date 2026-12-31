//! A rig's members are ranked by position. Each member's layout emits the
//! studs its plan lists a stage before its raise emits the pegs it lists,
//! and every stud's mark emits the tags listed for its key. A member may
//! host on a peg, which is its footprint: scheduling resolves the peg to
//! the raise that publishes it.
//!
//! In this rig, dispatch orders producers by rank, then stage. A producer is held
//! behind every emitter earlier in that order whose names are unsettled,
//! except one of its own stage, so an earlier member's raise never waits
//! for a later member's layout, while a member's raise still waits for its
//! own layout. Every producer after the first one held waits too: it may
//! read what that one publishes. A plan lists `key:length=occurrence` births,
//! `key:length~occurrence` renewable births, `key:length<parent#side` splits,
//! `key:length<a+b` merges and `key:length!` retirements.
mod braces;
mod cross_stage;
mod departures;
mod lineage;
mod name_wakes;
mod ordering;
mod partitions;
mod prerequisites;
mod queued_readers;
mod refined;
mod rig;

use super::fixture::config;
use crate::suite::fixture::PlanKey;
use rig::{Edit, Rig};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use worth_id::EntityId;
use worth_query_decl::lowering::{
    Declares, Entity, Footprint, Query, WorthEntity, WorthProducer, WorthQuery,
};
use worth_query_decl::{
    lowering::AllOpen, lowering::Emits, lowering::SplitsWith, worth_program, BoundedString,
    BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthEntity, WorthNameDiscriminator,
    WorthNameRole, WorthNamingScheme, WorthProducer, WorthQuery,
};
use worth_query_host::{
    EntityName, ExecutionRequestPolicy, Home, NamePlan, NameSelection, ProducerReads, ProducerStop,
    RamDisk, RamMedia, ResolvedName, RowSet, Unproduced,
};

#[derive(WorthEntity)]
#[worth(name = "rigging.frame")]
pub struct Frame {
    pub revision: u64,
}

#[derive(WorthEntity)]
#[worth(name = "rigging.member", disclosed_with = Frame)]
pub struct Member {
    pub frame: EntityRef<Frame>,
    pub position: u64,
    pub plan: BoundedString<64>,
    pub pegs: BoundedString<64>,
    #[worth(weak_ref = "host may disappear during regeneration")]
    pub host: Option<EntityRef<Peg>>,
    /// The member whose raise output this member's layout reads.
    #[worth(weak_ref = "prior member may be removed")]
    pub after: Option<EntityRef<Member>>,
    pub bias: u64,
}

#[derive(WorthEntity)]
#[worth(name = "rigging.stud", disclosed_with = Frame, via=frame, local_key=PlanKey)]
pub struct Stud {
    pub frame: EntityRef<Frame>,
    pub key: BoundedString<16>,
    pub length: u64,
}

#[derive(WorthEntity)]
#[worth(name = "rigging.peg", disclosed_with = Frame, via=frame, local_key=PlanKey)]
pub struct Peg {
    pub frame: EntityRef<Frame>,
    pub key: BoundedString<16>,
    pub length: u64,
}

#[derive(WorthEntity)]
#[worth(name = "rigging.tag", disclosed_with = Frame, via=frame, local_key=PlanKey)]
pub struct Tag {
    pub frame: EntityRef<Frame>,
    pub key: BoundedString<16>,
    pub length: u64,
}

/// An authored brace forbids the peg it rests on to leave from under it.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "rigging.brace", from = Peg, to = Peg, cross_context)]
pub struct Brace;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "rigging.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "rigging.side", role = Role)]
pub struct Side {
    pub index: u64,
}

#[derive(WorthNamingScheme)]
#[worth(name = "rigging.stud_names", entity = Stud, role = Role, split(Side = Side))]
pub struct StudNames;

#[derive(WorthNamingScheme)]
#[worth(name = "rigging.peg_names", entity = Peg, role = Role, split(Side = Side))]
pub struct PegNames;

#[derive(WorthNamingScheme)]
#[worth(name = "rigging.tag_names", entity = Tag, role = Role, split(Side = Side))]
pub struct TagNames;

#[derive(WorthQuery)]
#[worth(name = "rigging.studs", from = Stud, public, order_by(length))]
pub struct Studs;

#[derive(WorthQuery)]
#[worth(name = "rigging.pegs", from = Peg, public, order_by(length))]
pub struct Pegs;

#[derive(WorthQuery)]
#[worth(name = "rigging.tags", from = Tag, public, order_by(length))]
pub struct Tags;

#[derive(WorthProducer)]
#[worth(names(PegNames), name = "rigging.layout", subject = Member, output = u64, emits(Stud), rank = Member::POSITION, owner = Member::FRAME, reads(Member::{AFTER, BIAS, FRAME, HOST, PLAN, POSITION}, Stud::{KEY, LENGTH}), reads_earlier(Peg::LENGTH), uses_earlier(Raise))]
pub struct Layout;

#[derive(WorthProducer)]
#[worth(name = "rigging.raise", subject = Member, output = u64, emits(Peg), rank = Member::POSITION, owner = Member::FRAME, reads(Member::{BIAS, PEGS, POSITION}, Stud::LENGTH, Peg::LENGTH), names(StudNames,PegNames))]
pub struct Raise;

/// Unranked: its subjects are emitted studs.
#[derive(WorthProducer)]
#[worth(name = "rigging.mark", subject = Stud, output = u64, emits(Tag), reads(Stud::{KEY, LENGTH}, Tag::FRAME))]
pub struct Mark;

#[derive(WorthAction)]
#[worth(name = "rigging.build", writes(Frame, Member, Brace))]
pub struct Build {}

worth_program! {
    pub struct Rigging;
    name: "rigging.core",




    declare: [Frame, Member, Stud, Peg, Tag, Layout, Raise, Mark, Build, StudNames, PegNames, TagNames, Studs, Pegs, Tags, Brace],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn text<const N: usize>(value: &str) -> BoundedString<N> {
    BoundedString::new(value).unwrap()
}

/// Emit `plan`, building each listed row from its key and length. Answers
/// the slots in plan order.
fn lay<W, S, E>(
    rows: &mut RowSet<W>,
    plan: &str,
    row: impl Fn(&str, u64) -> worth_query_decl::lowering::New<E>,
) -> Result<Vec<worth_query_decl::lowering::Slot<E>>, ProducerStop>
where
    W: WorthProducer + Emits<E>,
    E: worth_query_decl::lowering::EmittedEntity<Key = PlanKey>,
    S: SplitsWith<Side, Target = E, Role = Role>,
{
    let mut slots = Vec::new();
    for entry in plan.split_whitespace() {
        let at = entry.find(['=', '~', '<', '!']).unwrap_or(entry.len());
        let (head, origin) = entry.split_at(at);
        let (key, length) = head.split_once(':').unwrap();
        let slot = rows.put(PlanKey::word(key), row(key, length.parse().unwrap()))?;
        slots.push(slot.clone());
        let name = if let Some(occurrence) = origin.strip_prefix('=') {
            NamePlan::birth::<S>(&PlanKey::word(occurrence))
        } else if let Some(occurrence) = origin.strip_prefix('~') {
            NamePlan::renewable_birth::<S>(&PlanKey::word(occurrence))
        } else if let Some((parent, side)) =
            origin.strip_prefix('<').and_then(|o| o.split_once('#'))
        {
            let side = Side {
                index: side.parse().unwrap(),
            };
            NamePlan::split::<S, _>(PlanKey::word(parent), Role::Side, side)
        } else if let Some(keys) = origin.strip_prefix('<') {
            let parents: Vec<_> = keys.split('+').map(PlanKey::word).collect();
            NamePlan::merge(&parents)
        } else if origin == "!" {
            NamePlan::retire()
        } else {
            continue;
        };
        rows.name(slot, name)?;
    }
    Ok(slots)
}

/// A name read through the scheme of the row that holds it.
#[derive(Clone, Copy)]
enum Watched {
    Stud(EntityName),
    Peg(EntityName),
}

/// The names member 1's layout and raise resolve; the raise lays `relay`
/// once its name retired. Member 0's raise reads the length of `stud`.
#[derive(Default)]
struct Watch {
    layout: Option<EntityName>,
    raise: Option<Watched>,
    split: Option<EntityName>,
    relay: Option<&'static str>,
    stud: Option<EntityRef<Stud>>,
}

/// One run: its producer, its member's position, and whether the name it
/// watches had retired.
type Seen = (&'static str, u64, Option<bool>);

/// The tags each stud's mark lists, by stud key.
type Marks = BTreeMap<String, String>;

#[derive(Clone, Default)]
struct Shared {
    watch: Arc<Mutex<Watch>>,
    seen: Arc<Mutex<Vec<Seen>>>,
    marks: Arc<Mutex<Marks>>,
}

fn retired<
    S: worth_query_decl::lowering::WorthNamingScheme,
    C: worth_query_decl::lowering::ReadsNames<S>,
>(
    r: &mut ProducerReads<'_, C>,
    name: EntityName,
) -> Result<bool, ProducerStop> {
    let resolved = r.resolve_name::<S>(name, NameSelection::Exact)?;
    Ok(matches!(resolved, ResolvedName::Retired { .. }))
}

fn open(shared: &Shared) -> Home<Rigging> {
    let (layout, raise, mark) = (shared.clone(), shared.clone(), shared.clone());
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    Home::<Rigging>::builder(RamMedia::new(&RamDisk::new()), config().workers(policy))
        .footprint(Member::HOST, |host: Option<EntityRef<Peg>>| {
            Footprint::Keys(Vec::new()).referencing(host.map(|peg| peg.id()))
        })
        .produce_rows::<Layout>(move |r, id, rows| {
            let position = r.read_field(id, Member::POSITION)?;
            let plan = r.read_field(id, Member::PLAN)?;
            lay::<_, StudNames, _>(rows, plan.as_str(), |key, length| NewStud {
                key: text(key),
                length,
            })?;
            let watched = (position == 1).then(|| layout.watch.lock().unwrap().layout);
            let seen = (watched.flatten())
                .map(|name| retired::<PegNames, _>(r, name))
                .transpose()?;
            layout.seen.lock().unwrap().push(("layout", position, seen));
            let mut total = r.read_field(id, Member::BIAS)?;
            if let Some(after) = r.read_field(id, Member::AFTER)? {
                total += r.earlier().output::<Raise>(after)?.unwrap_or_default();
            }
            if let Some(host) = r.read_field(id, Member::HOST)?
                && r.earlier().exists(host)?
            {
                total += r.earlier().read_field(host, Peg::LENGTH)?;
            }
            Ok(total)
        })
        .produce_rows::<Raise>(move |r, id, rows| {
            let position = r.read_field(id, Member::POSITION)?;
            let stud = raise.watch.lock().unwrap().stud.filter(|_| position == 0);
            if let Some(stud) = stud {
                r.read_field(stud, Stud::LENGTH)?;
            }
            let watch = (position == 1).then(|| {
                let watch = raise.watch.lock().unwrap();
                (watch.raise, watch.split, watch.relay)
            });
            let (watched, split, relay) = watch.unwrap_or_default();
            let seen = match watched {
                Some(Watched::Stud(name)) => Some(retired::<StudNames, _>(r, name)?),
                Some(Watched::Peg(name)) => Some(retired::<PegNames, _>(r, name)?),
                None => None,
            };
            raise.seen.lock().unwrap().push(("raise", position, seen));
            let pegs = r.read_field(id, Member::PEGS)?;
            let divided = match split {
                Some(name) => matches!(
                    r.resolve_name::<StudNames>(name, NameSelection::AllDescendants),
                    Ok(ResolvedName::Exact(_) | ResolvedName::Plural(_))
                ),
                None => false,
            };
            let laid = relay.filter(|_| seen == Some(true) || divided);
            lay::<_, PegNames, _>(rows, laid.unwrap_or(pegs.as_str()), |key, length| NewPeg {
                key: text(key),
                length,
            })?;
            Ok(r.read_field(id, Member::BIAS)?)
        })
        .produce_rows::<Mark>(move |r, id, rows| {
            let key = r.read_field(id, Stud::KEY)?;
            let plan = mark.marks.lock().unwrap().get(key.as_str()).cloned();
            lay::<_, TagNames, _>(rows, &plan.unwrap_or_default(), |key, length| NewTag {
                key: text(key),
                length,
            })?;
            Ok(r.read_field(id, Stud::LENGTH)?)
        })
        .open()
        .unwrap()
        .0
}

impl Shared {
    fn mark(&self, marks: &[(&str, &str)]) {
        let mut listed = self.marks.lock().unwrap();
        listed.clear();
        listed.extend(marks.iter().map(|&(k, v)| (k.to_owned(), v.to_owned())));
    }
}
