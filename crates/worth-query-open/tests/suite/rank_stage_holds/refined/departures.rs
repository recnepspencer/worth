//! Rank one owns a named stud. A reader at a later stage first looks
//! up its name in the commit that retires, omits or splits it.
use super::*;
use std::sync::OnceLock;
use worth_query_host::SnapshotRead;

// Changing Layout would also mark its footprint consumer. A separate
// stage-zero scalar can release rank two without a pending Raise at zero.
#[derive(WorthProducer)]
#[worth(name = "rigging.measure", subject = Member, output = u64, rank = Member::POSITION, owner = Member::FRAME, reads(Member::PEGS))]
pub struct Measure;

// This program publishes only studs. Its layout has no earlier peg input.
#[derive(WorthProducer)]
#[worth(name = "rigging.layout", subject = Member, output = u64, emits(Stud), rank = Member::POSITION, owner = Member::FRAME, reads(Member::{AFTER, BIAS, HOST, PLAN, POSITION}))]
pub struct Layout;

#[derive(WorthProducer)]
#[worth(name = "rigging.raise", subject = Member, output = u64, rank = Member::POSITION, owner = Member::FRAME, footprint = Layout, reads(Member::{BIAS, PEGS, POSITION}, Stud::LENGTH), names(StudNames))]
pub struct Raise;

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "rigging.framing_op")]
#[repr(u8)]
pub enum FramingOp {
    Seed {
        with_last: bool,
    } = 1,
    Trigger {
        reader: EntityRef<Member>,
        first: EntityRef<Member>,
        owner: EntityRef<Member>,
        last: Option<EntityRef<Member>>,
        mode: u8,
    } = 2,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.framing_out",version=1,life=owner)]
pub struct FramingOut {
    pub first: Option<EntityRef<Member>>,
    pub owner: Option<EntityRef<Member>>,
    pub last: Option<EntityRef<Member>>,
}

#[worth_query_host::action(name = "rigging.framing_build", writes(Frame, Member))]
pub fn build(
    d: &mut worth_query_host::Draft<'_, Framing, Build>,
    op: FramingOp,
) -> Result<FramingOut, worth_query_host::Error> {
    let mut out = FramingOut::default();
    match op {
        FramingOp::Seed { with_last } => {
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
            out.first = Some(d.insert(member(0, ""))?);
            out.owner = Some(d.insert(member(1, "s:1=stud"))?);
            if with_last {
                out.last = Some(d.insert(member(2, ""))?);
            }
        }
        FramingOp::Trigger {
            reader,
            first,
            owner,
            last,
            mode,
        } => {
            d.set(reader, Member::BIAS, 1)?;
            let plan = match mode {
                0 => "s:1!",
                1 => "",
                _ => {
                    d.set(first, Member::PEGS, text("a:1"))?;
                    d.set(last.unwrap(), Member::PLAN, text("y:1<s#2"))?;
                    "x:1<s#1"
                }
            };
            d.set(owner, Member::PLAN, text(plan))?;
        }
    }
    Ok(out)
}

worth_program! {
    pub struct Framing;
    name: "rigging.framing",




    declare: [Frame, Member, Stud, Peg, Measure, Layout, Raise, Build, StudNames, Studs, Brace],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Copy)]
pub(super) enum Change {
    Retire,
    Omit,
    Split,
}

fn open(watched: Arc<OnceLock<EntityName>>, change: Change) -> Home<Framing> {
    let policy = ExecutionRequestPolicy::Automatic(4.try_into().unwrap());
    worth_query_open::HomeBuilder::<Framing>::new(
        RamMedia::new(&RamDisk::new()),
        config().workers(policy),
    )
    // The first two members are independent. In the split, an
    // authored edge from zero to two keeps the second side out
    // of the first prefix while rank one emits the first side.
    .bind_footprint(Member::POSITION, 1, |rank| Footprint::Keys(vec![rank % 2]))
    .bind_stage_footprint::<Raise>(1, |rank| Footprint::Keys(vec![rank]).into())
    .bind_producer::<Measure>(|r, id| {
        Ok(u64::from(
            !r.read_field(id, Member::PEGS)?.as_str().is_empty(),
        ))
    })
    .bind_row_producer::<Layout>(|r, id, rows| {
        let plan = r.read_field(id, Member::PLAN)?;
        lay::<_, StudNames, _>(rows, plan.as_str(), |key, length| NewStud {
            key: text(key),
            length,
        })?;
        Ok(r.read_field(id, Member::POSITION)?)
    })
    .bind_producer::<Raise>(move |r, id| {
        if r.read_field(id, Member::BIAS)? == 0 {
            return Ok(0);
        }
        // A second wake must never mask a torn first read.
        let name = *watched.get().unwrap();
        match change {
            Change::Retire | Change::Omit => {
                let seen = r.resolve_name(name, NameSelection::Exact)?;
                assert!(matches!(seen, ResolvedName::Retired { .. }), "{seen:?}");
            }
            Change::Split => {
                let seen = r.resolve_side::<StudNames, _>(name, Role::Side, &Side { index: 1 })?;
                let ResolvedName::Exact(x) = seen else {
                    panic!("missing split side: {seen:?}");
                };
                assert!(r.name_of(x)?.is_some(), "unnamed split side");
            }
        }
        Ok(1)
    })
    .open()
    .unwrap()
    .0
}

pub(super) fn check(change: Change) {
    let watched = Arc::new(OnceLock::new());
    let home = open(watched.clone(), change);
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let seeded = s
        .act(Build {
            op: FramingOp::Seed {
                with_last: matches!(change, Change::Split),
            },
        })
        .unwrap();
    let (first, owner, last) = (seeded.first.unwrap(), seeded.owner.unwrap(), seeded.last);
    let pin = s.pin().unwrap();
    let stud = pin.query(Studs).unwrap().rows()[0].id().unwrap();
    watched
        .set(pin.name_of(stud.id()).unwrap().unwrap())
        .unwrap();

    let reader = if last.is_some() { owner } else { first };
    let mode = match change {
        Change::Retire => 0,
        Change::Omit => 1,
        Change::Split => 2,
    };
    s.act(Build {
        op: FramingOp::Trigger {
            reader,
            first,
            owner,
            last,
            mode,
        },
    })
    .unwrap();
    assert_eq!(s.pin().unwrap().output::<Raise>(reader).unwrap(), Some(1));
}
