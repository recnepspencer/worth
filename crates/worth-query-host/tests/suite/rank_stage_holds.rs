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
use worth_query_decl::{
    worth_program, AllOpen, BoundedString, BranchAuthorization, Declares, Emits, Entity, EntityRef,
    Footprint, Query, RebacPolicy, SplitsWith, WorthAction, WorthEntity, WorthNameDiscriminator,
    WorthNameRole, WorthNamingScheme, WorthProducer, WorthQuery, WorthSchema,
};
use worth_query_host::{
    EntityName, ExecutionRequestPolicy, Home, NamePlan, NameSelection, ProducerReads, RamDisk,
    RamMedia, ResolvedName, RowSet, Unproduced,
};

#[derive(WorthSchema)]
#[worth(entity = "rigging.frame")]
pub struct Frame {
    pub revision: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "rigging.member", disclosed_with = Frame)]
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

#[derive(WorthSchema)]
#[worth(entity = "rigging.stud", disclosed_with = Frame, via=frame, local_key=PlanKey)]
pub struct Stud {
    pub frame: EntityRef<Frame>,
    pub key: BoundedString<16>,
    pub length: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "rigging.peg", disclosed_with = Frame, via=frame, local_key=PlanKey)]
pub struct Peg {
    pub frame: EntityRef<Frame>,
    pub key: BoundedString<16>,
    pub length: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "rigging.tag", disclosed_with = Frame, via=frame, local_key=PlanKey)]
pub struct Tag {
    pub frame: EntityRef<Frame>,
    pub key: BoundedString<16>,
    pub length: u64,
}

/// An authored brace forbids the peg it rests on to leave from under it.
#[derive(WorthSchema)]
#[worth(relation = "rigging.brace", from = Peg, to = Peg, cross_context)]
pub struct Brace;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "rigging.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace = "rigging.side", role = Role)]
pub struct Side {
    pub index: u64,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "rigging.stud_names", entity = Stud, role = Role, split(Side = Side))]
pub struct StudNames;

#[derive(WorthNamingScheme)]
#[worth(scheme = "rigging.peg_names", entity = Peg, role = Role, split(Side = Side))]
pub struct PegNames;

#[derive(WorthNamingScheme)]
#[worth(scheme = "rigging.tag_names", entity = Tag, role = Role, split(Side = Side))]
pub struct TagNames;

#[derive(WorthQuery)]
#[worth(query = "rigging.studs", from = Stud, public, order_by(length))]
pub struct Studs;

#[derive(WorthQuery)]
#[worth(query = "rigging.pegs", from = Peg, public, order_by(length))]
pub struct Pegs;

#[derive(WorthQuery)]
#[worth(query = "rigging.tags", from = Tag, public, order_by(length))]
pub struct Tags;

#[derive(WorthProducer)]
#[worth(producer = "rigging.layout", evaluation = fresh, output = u64,
        reads(Member, Stud), reads_earlier(Peg), required, emits(Stud), rank = Member::POSITION,
        owner = Member::FRAME)]
pub struct Layout;

#[derive(WorthProducer)]
#[worth(producer = "rigging.raise", evaluation = fresh, output = u64,
        reads(Member, Stud, Peg), required, emits(Peg), rank = Member::POSITION,
        owner = Member::FRAME)]
pub struct Raise;

/// Unranked: its subjects are emitted studs.
#[derive(WorthProducer)]
#[worth(producer = "rigging.mark", evaluation = fresh, output = u64, reads(Stud, Tag),
        required, emits(Tag))]
pub struct Mark;

#[derive(WorthAction)]
#[worth(action = "rigging.build", writes(Frame, Member, Brace))]
pub struct Build {}

worth_program! {
    pub struct Rigging;
    name: "rigging.core",
    entities: [Frame, Member, Stud, Peg, Tag],
    relations: [Brace],
    actions: [Build],
    producers: [Layout, Raise, Mark],
    queries: [Studs, Pegs, Tags],
    naming: [StudNames, PegNames, TagNames],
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
    row: impl Fn(&str, u64) -> worth_query_decl::New<E>,
) -> Result<Vec<worth_query_host::Slot<E>>, Unproduced>
where
    W: WorthProducer + Emits<E>,
    E: worth_query_decl::EmittedEntity<Key = PlanKey>,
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

/// The names member 1's layout and raise resolve; the raise lays `relay`
/// once its name retired. Member 0's raise reads the length of `stud`.
#[derive(Default)]
struct Watch {
    layout: Option<EntityName>,
    raise: Option<EntityName>,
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

fn retired(
    r: &mut ProducerReads<'_, '_, '_>,
    name: Option<EntityName>,
) -> Result<Option<bool>, Unproduced> {
    let Some(name) = name else {
        return Ok(None);
    };
    let resolved = r.resolve_name(name, NameSelection::Exact)?;
    Ok(Some(matches!(resolved, ResolvedName::Retired { .. })))
}

fn open(shared: &Shared) -> Home<Rigging> {
    let (layout, raise, mark) = (shared.clone(), shared.clone(), shared.clone());
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    Home::<Rigging>::builder(RamMedia::new(&RamDisk::new()), config().workers(policy))
        .footprint(Member::HOST, |host: Option<EntityRef<Peg>>| {
            Footprint::Keys(Vec::new()).referencing(host.map(|peg| peg.id()))
        })
        .produce_rows::<Layout, Member>(move |r, id, rows| {
            let position = r.field(id, Member::POSITION)?;
            let plan = r.field(id, Member::PLAN)?;
            lay::<_, StudNames, _>(rows, plan.as_str(), |key, length| NewStud {
                key: text(key),
                length,
            })?;
            let watched = (position == 1).then(|| layout.watch.lock().unwrap().layout);
            let seen = retired(r, watched.flatten())?;
            layout.seen.lock().unwrap().push(("layout", position, seen));
            let mut total = r.field(id, Member::BIAS)?;
            if let Some(after) = r.field(id, Member::AFTER)? {
                total += r.produced::<Raise, _>(after)?.unwrap_or_default();
            }
            if let Some(host) = r.field(id, Member::HOST)?
                && r.exists(host)?
            {
                total += r.field(host, Peg::LENGTH)?;
            }
            Ok(total)
        })
        .produce_rows::<Raise, Member>(move |r, id, rows| {
            let position = r.field(id, Member::POSITION)?;
            let stud = raise.watch.lock().unwrap().stud.filter(|_| position == 0);
            if let Some(stud) = stud {
                r.field(stud, Stud::LENGTH)?;
            }
            let watch = (position == 1).then(|| {
                let watch = raise.watch.lock().unwrap();
                (watch.raise, watch.split, watch.relay)
            });
            let (watched, split, relay) = watch.unwrap_or_default();
            let seen = retired(r, watched)?;
            raise.seen.lock().unwrap().push(("raise", position, seen));
            let pegs = r.field(id, Member::PEGS)?;
            let divided = match split {
                Some(name) => matches!(
                    r.resolve_name(name, NameSelection::AllDescendants),
                    Ok(ResolvedName::Exact(_) | ResolvedName::Plural(_))
                ),
                None => false,
            };
            let laid = relay.filter(|_| seen == Some(true) || divided);
            lay::<_, PegNames, _>(rows, laid.unwrap_or(pegs.as_str()), |key, length| NewPeg {
                key: text(key),
                length,
            })?;
            r.field(id, Member::BIAS)
        })
        .produce_rows::<Mark, Stud>(move |r, id, rows| {
            let key = r.field(id, Stud::KEY)?;
            let plan = mark.marks.lock().unwrap().get(key.as_str()).cloned();
            lay::<_, TagNames, _>(rows, &plan.unwrap_or_default(), |key, length| NewTag {
                key: text(key),
                length,
            })?;
            r.field(id, Stud::LENGTH)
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
