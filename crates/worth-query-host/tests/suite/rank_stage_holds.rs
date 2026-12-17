//! A rig's members are ranked by position. Each member's layout emits the
//! studs its plan lists a stage before its raise emits the pegs it lists,
//! and every stud's mark emits the tags listed for its key. A member may
//! host on a peg, which is its footprint: scheduling resolves the peg to
//! the raise that publishes it.
//!
//! Dispatch orders ranked producers by rank, then stage. A producer is held
//! behind every emitter earlier in that order whose names are unsettled,
//! except one of its own stage, so an earlier member's raise never waits
//! for a later member's layout, while a member's raise still waits for its
//! own layout. A plan lists `key:length=occurrence` births,
//! `key:length<parent#side` splits and `key:length!` retirements.
mod departures;
mod ordering;

use super::fixture::{config, principal, OWNER};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use worth_id::EntityId;
use worth_query_decl::{
    worth_program, AllOpen, BoundedString, BranchAuthorization, Declares, Emits, Entity, EntityRef,
    Footprint, Query, RebacPolicy, SplitsWith, WorthAction, WorthEntity, WorthNameDiscriminator,
    WorthNameRole, WorthNamingScheme, WorthProducer, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Acted, Committed, Emit, EntityName, Error, ExecutionRequestPolicy, Home, NamePlan,
    NameSelection, ProducerReads, RamDisk, RamMedia, ResolvedName, RowSet, Run, Session,
    Unproduced,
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
    pub host: Option<EntityRef<Peg>>,
    /// The member whose raise output this member's layout reads.
    pub after: Option<EntityRef<Member>>,
    pub bias: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "rigging.stud", disclosed_with = Frame)]
pub struct Stud {
    pub frame: EntityRef<Frame>,
    pub key: BoundedString<16>,
    pub length: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "rigging.peg", disclosed_with = Frame)]
pub struct Peg {
    pub frame: EntityRef<Frame>,
    pub key: BoundedString<16>,
    pub length: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "rigging.tag", disclosed_with = Frame)]
pub struct Tag {
    pub frame: EntityRef<Frame>,
    pub key: BoundedString<16>,
    pub length: u64,
}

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
        reads(Member, Stud, Peg), required, emits(Stud), rank = Member::POSITION,
        owner = Member::FRAME, stage = 0)]
pub struct Layout;

#[derive(WorthProducer)]
#[worth(producer = "rigging.raise", evaluation = fresh, output = u64,
        reads(Member, Stud, Peg), required, emits(Peg), rank = Member::POSITION,
        owner = Member::FRAME, stage = 1)]
pub struct Raise;

/// Unranked: its subjects are emitted studs.
#[derive(WorthProducer)]
#[worth(producer = "rigging.mark", evaluation = fresh, output = u64, reads(Stud, Tag),
        required, emits(Tag))]
pub struct Mark;

#[derive(WorthAction)]
#[worth(action = "rigging.build", writes(Frame, Member))]
pub struct Build {}

worth_program! {
    pub struct Rigging;
    name: "rigging.core",
    entities: [Frame, Member, Stud, Peg, Tag],
    actions: [Build],
    producers: [Layout, Raise, Mark],
    queries: [Studs, Pegs, Tags],
    naming: [StudNames, PegNames, TagNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn text<const N: usize>(value: &str) -> BoundedString<N> {
    BoundedString::new(value).unwrap()
}

/// Emit `plan`, building each listed row from its key and length.
fn lay<W, S, E>(
    rows: &mut RowSet<W>,
    plan: &str,
    row: impl Fn(&str, u64) -> E,
) -> Result<(), Unproduced>
where
    W: WorthProducer + Emits<E>,
    E: WorthEntity,
    S: SplitsWith<Side, Target = E, Role = Role>,
{
    for entry in plan.split_whitespace() {
        let at = entry.find(['=', '<', '!']).unwrap_or(entry.len());
        let (head, origin) = entry.split_at(at);
        let (key, length) = head.split_once(':').unwrap();
        let slot = rows.put(key.as_bytes(), row(key, length.parse().unwrap()))?;
        let name = if let Some(occurrence) = origin.strip_prefix('=') {
            NamePlan::birth::<S>(occurrence.as_bytes())
        } else if let Some((parent, side)) =
            origin.strip_prefix('<').and_then(|o| o.split_once('#'))
        {
            let side = Side {
                index: side.parse().unwrap(),
            };
            NamePlan::split::<S, _>(parent.as_bytes(), Role::Side, side)
        } else if origin == "!" {
            NamePlan::retire()
        } else {
            continue;
        };
        rows.name(slot, name)?;
    }
    Ok(())
}

/// The names member 1's layout and raise resolve; the raise lays `relay` once its name retired.
#[derive(Default)]
struct Watch {
    layout: Option<EntityName>,
    raise: Option<EntityName>,
    relay: Option<&'static str>,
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
            let (frame, position) = (r.field(id, Member::FRAME)?, r.field(id, Member::POSITION)?);
            let plan = r.field(id, Member::PLAN)?;
            lay::<_, StudNames, _>(rows, plan.as_str(), |key, length| Stud {
                frame,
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
            let (frame, position) = (r.field(id, Member::FRAME)?, r.field(id, Member::POSITION)?);
            let watch = (position == 1).then(|| {
                let watch = raise.watch.lock().unwrap();
                (watch.raise, watch.relay)
            });
            let (watched, relay) = watch.unwrap_or_default();
            let seen = retired(r, watched)?;
            raise.seen.lock().unwrap().push(("raise", position, seen));
            let pegs = r.field(id, Member::PEGS)?;
            let laid = relay.filter(|_| seen == Some(true));
            lay::<_, PegNames, _>(rows, laid.unwrap_or(pegs.as_str()), |key, length| Peg {
                frame,
                key: text(key),
                length,
            })?;
            r.field(id, Member::BIAS)
        })
        .produce_rows::<Mark, Stud>(move |r, id, rows| {
            let (frame, key) = (r.field(id, Stud::FRAME)?, r.field(id, Stud::KEY)?);
            let plan = mark.marks.lock().unwrap().get(key.as_str()).cloned();
            lay::<_, TagNames, _>(rows, &plan.unwrap_or_default(), |key, length| Tag {
                frame,
                key: text(key),
                length,
            })?;
            r.field(id, Stud::LENGTH)
        })
        .open()
        .unwrap()
        .0
}

/// An edit of one member, or the member's removal.
enum Edit<'a> {
    Plan(&'a str),
    Pegs(&'a str),
    Host(Option<EntityRef<Peg>>),
    After(usize),
    Bias(u64),
    Delete,
}

struct Rig {
    shared: Shared,
    _home: Home<Rigging>,
    s: Session<Rigging>,
    members: Vec<EntityRef<Member>>,
}

impl Rig {
    /// One frame with a member at each position, laying out `plans` and
    /// raising `pegs`; each stud's mark lists the tags `marks` gives it.
    fn new(plans: &[&str], pegs: &[&str], marks: &[(&str, &str)]) -> Self {
        let shared = Shared::default();
        shared.mark(marks);
        let home = open(&shared);
        let who = principal(&home, "rigger", OWNER);
        let s = home.session(who).unwrap();
        let (members, _) = s
            .act::<Build, _>(Run::Fresh, who, None, |d| {
                let frame = d.insert(Frame { revision: 0 })?;
                let mut members = Vec::new();
                for (position, (plan, pegs)) in (0..).zip(plans.iter().zip(pegs)) {
                    members.push(d.insert(Member {
                        frame,
                        position,
                        plan: text(plan),
                        pegs: text(pegs),
                        host: None,
                        after: None,
                        bias: 0,
                    })?);
                }
                Ok(members)
            })
            .and_then(Acted::executed)
            .unwrap();
        Self {
            shared,
            _home: home,
            s,
            members,
        }
    }

    /// Apply `edits` in one commit.
    fn edit(&self, edits: &[(usize, Edit<'_>)]) -> Result<Committed, Error> {
        self.s
            .act::<Build, _>(Run::Fresh, self.s.principal(), None, |d| {
                for (at, edit) in edits {
                    let id = self.members[*at];
                    match edit {
                        Edit::Plan(plan) => d.set(id, Member::PLAN, text(plan))?,
                        Edit::Pegs(pegs) => d.set(id, Member::PEGS, text(pegs))?,
                        Edit::Host(host) => d.set(id, Member::HOST, *host)?,
                        Edit::After(at) => d.set(id, Member::AFTER, Some(self.members[*at]))?,
                        Edit::Bias(bias) => d.set(id, Member::BIAS, *bias)?,
                        Edit::Delete => d.delete(id)?,
                    }
                }
                Ok(())
            })
            .and_then(Acted::executed)
            .map(|(_, receipt)| receipt)
    }

    /// The live row of `query` whose key `key_of` reads as `key`.
    fn row<Q>(&self, query: Q, key: &str, key_of: fn(Q::From) -> String) -> EntityRef<Q::From>
    where
        Q: WorthQuery,
        Q::From: AllOpen,
        Rigging: Declares<Query, Q> + Declares<Entity, Q::From>,
    {
        let pin = self.s.pin().unwrap();
        let page = pin.query(query).unwrap();
        let mut ids = page.rows().iter().map(|r| r.id().unwrap());
        ids.find(|&id| key_of(pin.row(id).unwrap()) == key).unwrap()
    }

    fn peg(&self, key: &str) -> EntityRef<Peg> {
        self.row(Pegs, key, |peg| peg.key.as_str().to_owned())
    }

    fn stud(&self, key: &str) -> EntityRef<Stud> {
        self.row(Studs, key, |stud| stud.key.as_str().to_owned())
    }

    fn tag(&self, key: &str) -> EntityRef<Tag> {
        self.row(Tags, key, |tag| tag.key.as_str().to_owned())
    }

    fn name_of<E: WorthEntity>(&self, row: EntityRef<E>) -> EntityName {
        self.s.pin().unwrap().name_of(row.id()).unwrap().unwrap()
    }

    fn resolve(&self, name: EntityName, selection: NameSelection) -> ResolvedName<EntityId> {
        self.s.pin().unwrap().resolve_name(name, selection).unwrap()
    }

    fn output(&self, at: usize) -> u64 {
        let pin = self.s.pin().unwrap();
        pin.produced::<Layout, _>(self.members[at])
            .unwrap()
            .unwrap()
    }
}

impl Shared {
    fn mark(&self, marks: &[(&str, &str)]) {
        let mut listed = self.marks.lock().unwrap();
        listed.clear();
        listed.extend(marks.iter().map(|&(k, v)| (k.to_owned(), v.to_owned())));
    }
}
