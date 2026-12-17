//! A retirement relayed down a ranked line: each runner's baton keeps its
//! name while the previous runner's baton does, and retires it once that
//! one has retired. Every leg wakes only once names settle, one leg per
//! settlement, so the relay advances a new runner each time and settles
//! however long the line, unlike feedback that wakes the same producers
//! again.
use super::fixture::{config, principal, OWNER};
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthNameRole,
    WorthNamingScheme, WorthProducer, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Acted, Emit, EntityName, Home, NamePlan, NameSelection, RamDisk, RamMedia, ResolvedName, Run,
};

#[derive(WorthSchema)]
#[worth(entity = "relay.line")]
pub struct Line {
    pub dropped: bool,
}

#[derive(WorthSchema)]
#[worth(entity = "relay.runner", disclosed_with = Line)]
pub struct Runner {
    pub line: EntityRef<Line>,
    pub leg: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "relay.baton", disclosed_with = Line)]
pub struct Baton {
    pub line: EntityRef<Line>,
    pub leg: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "relay.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "relay.batons", entity = Baton, role = Role)]
pub struct BatonNames;

#[derive(WorthQuery)]
#[worth(query = "relay.all_batons", from = Baton, public, order_by(leg))]
pub struct Batons;

/// Carries the leg's baton, named while the previous leg's name lives.
#[derive(WorthProducer)]
#[worth(producer = "relay.carry", evaluation = fresh, output = u64, reads(Line, Runner, Baton),
        required, emits(Baton), rank = Runner::LEG, owner = Runner::LINE, stage = 0)]
pub struct Carry;

#[derive(WorthAction)]
#[worth(action = "relay.drop", writes(Line, Runner))]
pub struct Drop {}

worth_program! {
    pub struct Relay;
    name: "relay.core",
    entities: [Line, Runner, Baton],
    actions: [Drop],
    producers: [Carry],
    queries: [Batons],
    naming: [BatonNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The batons' names by leg, once every leg holds one.
type Names = Arc<Mutex<Vec<EntityName>>>;

fn open(names: &Names) -> Home<Relay> {
    let names = names.clone();
    Home::<Relay>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<Carry, Runner>(move |r, runner, rows| {
            let (line, leg) = (
                r.field(runner, Runner::LINE)?,
                r.field(runner, Runner::LEG)?,
            );
            let previous = leg.checked_sub(1).and_then(|at| {
                let names = names.lock().unwrap();
                names.get(usize::try_from(at).unwrap()).copied()
            });
            let dropped = match previous {
                Some(name) => matches!(
                    r.resolve_name(name, NameSelection::Exact)?,
                    ResolvedName::Retired { .. }
                ),
                None => r.field(line, Line::DROPPED)?,
            };
            let baton = rows.put(b"baton", Baton { line, leg })?;
            let plan = match dropped {
                true => NamePlan::retire(),
                false => NamePlan::birth::<BatonNames>(&leg.to_le_bytes()),
            };
            rows.name(baton, plan)?;
            Ok(leg)
        })
        .open()
        .unwrap()
        .0
}

#[test]
fn a_retirement_relayed_down_five_ranks_settles_in_one_commit() {
    let names = Names::default();
    let home = open(&names);
    let who = principal(&home, "coach", OWNER);
    let s = home.session(who).unwrap();
    let (line, _) = s
        .act::<Drop, _>(Run::Fresh, who, None, |d| {
            let line = d.insert(Line { dropped: false })?;
            for leg in 0..5 {
                d.insert(Runner { line, leg })?;
            }
            Ok(line)
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let batons: Vec<_> = (pin.query(Batons).unwrap().rows().iter())
        .map(|row| row.id().unwrap().id())
        .collect();
    assert_eq!(batons.len(), 5);
    *names.lock().unwrap() = batons
        .iter()
        .map(|&baton| pin.name_of(baton).unwrap().unwrap())
        .collect();

    let (_, receipt) = s
        .act::<Drop, _>(Run::Fresh, who, None, |d| d.set(line, Line::DROPPED, true))
        .and_then(Acted::executed)
        .expect("a relay down five legs settles");
    // Each later leg runs again once its predecessor's name has retired.
    assert!(receipt.derived().evaluated >= 5, "{:?}", receipt.derived());
    let pin = s.pin().unwrap();
    for name in names.lock().unwrap().iter() {
        assert!(matches!(
            pin.resolve_name(*name, NameSelection::Exact).unwrap(),
            ResolvedName::Retired { .. }
        ));
    }
}
