//! Rank one owns a named stud. A reader at a later stage first looks
//! up its name in the commit that retires, omits or splits it.
use super::*;
use std::sync::OnceLock;

// Changing Layout would also mark its footprint consumer. A separate
// stage-zero scalar can release rank two without a pending Raise at zero.
#[derive(WorthProducer)]
#[worth(producer = "rigging.measure", evaluation = fresh, output = u64,
        reads(Member), required, rank = Member::POSITION,
        owner = Member::FRAME)]
pub struct Measure;

// This program publishes only studs. Its layout has no earlier peg input.
#[derive(WorthProducer)]
#[worth(producer = "rigging.layout", evaluation = fresh, output = u64,
        reads(Member), required, emits(Stud), rank = Member::POSITION,
        owner = Member::FRAME)]
pub struct Layout;

#[derive(WorthProducer)]
#[worth(producer = "rigging.raise", evaluation = fresh, output = u64,
        reads(Member, Stud), required, rank = Member::POSITION,
        owner = Member::FRAME, footprint = Layout)]
pub struct Raise;

worth_program! {
    pub struct Framing;
    name: "rigging.framing",
    entities: [Frame, Member, Stud, Peg],
    relations: [Brace],
    actions: [Build],
    producers: [Measure, Layout, Raise],
    queries: [Studs],
    naming: [StudNames],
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
    Home::<Framing>::builder(RamMedia::new(&RamDisk::new()), config().workers(policy))
        // The first two members are independent. In the split, an
        // authored edge from zero to two keeps the second side out
        // of the first prefix while rank one emits the first side.
        .footprint(Member::POSITION, |rank| Footprint::Keys(vec![rank % 2]))
        .stage_footprint::<Raise>(1, |rank| Footprint::Keys(vec![rank]).into())
        .produce::<Measure, Member>(|r, id| {
            Ok(u64::from(!r.field(id, Member::PEGS)?.as_str().is_empty()))
        })
        .produce_rows::<Layout, Member>(|r, id, rows| {
            let frame = r.field(id, Member::FRAME)?;
            let plan = r.field(id, Member::PLAN)?;
            lay::<_, StudNames, _>(rows, plan.as_str(), |key, length| Stud {
                frame,
                key: text(key),
                length,
            })?;
            r.field(id, Member::POSITION)
        })
        .produce::<Raise, Member>(move |r, id| {
            if r.field(id, Member::BIAS)? == 0 {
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
                    let seen =
                        r.resolve_side::<StudNames, _>(name, Role::Side, &Side { index: 1 })?;
                    let ResolvedName::Exact(x) = seen else {
                        return Err(Unproduced::refused("missing split side"));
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
    let ((first, owner, last), _) = s
        .act::<Build, _>(Run::Fresh, who, None, |d| {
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
            let first = d.insert(member(0, ""))?;
            let owner = d.insert(member(1, "s:1=stud"))?;
            let last = matches!(change, Change::Split)
                .then(|| d.insert(member(2, "")))
                .transpose()?;
            Ok((first, owner, last))
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let stud = pin.query(Studs).unwrap().rows()[0].id().unwrap();
    watched
        .set(pin.name_of(stud.id()).unwrap().unwrap())
        .unwrap();

    let reader = if last.is_some() { owner } else { first };
    s.act::<Build, _>(Run::Fresh, who, None, |d| {
        // Only Raise reads BIAS. In both retirement cases Layout(0)
        // stays clean, leaving Layout(1) as the only pending writer.
        d.set(reader, Member::BIAS, 1)?;
        let plan = match change {
            Change::Retire => "s:1!",
            Change::Omit => "",
            Change::Split => {
                d.set(first, Member::PEGS, text("a:1"))?;
                d.set(last.unwrap(), Member::PLAN, text("y:1<s#2"))?;
                "x:1<s#1"
            }
        };
        d.set(owner, Member::PLAN, text(plan))
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(
        s.pin().unwrap().produced::<Raise, _>(reader).unwrap(),
        Some(1)
    );
}
