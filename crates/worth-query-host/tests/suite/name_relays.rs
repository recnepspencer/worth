//! A retirement relayed down a ranked line: each runner's baton keeps its
//! name while the previous runner's baton does, and retires it once that
//! one has retired. Every leg wakes only once names settle, one leg per
//! settlement, so the relay advances a new runner each time and settles
//! however long the line, unlike feedback that wakes the same producers
//! again. The runners carry a stage after the line's flags are raised, so
//! the drop marks every runner before the flag stage's names settle: those
//! runners were waiting already, and that boundary woke none of them.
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

/// Raised for every runner a stage before any baton is carried.
#[derive(WorthSchema)]
#[worth(entity = "relay.flag", disclosed_with = Line)]
pub struct Flag {
    pub line: EntityRef<Line>,
    pub raised: bool,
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

/// Writes the runner's flag from the line, naming nothing.
#[derive(WorthProducer)]
#[worth(producer = "relay.signal", evaluation = fresh, output = u64, reads(Line, Runner),
        required, emits(Flag), rank = Runner::LEG, owner = Runner::LINE, stage = 0)]
pub struct Signal;

/// Carries the leg's baton, named while the previous leg's name lives.
#[derive(WorthProducer)]
#[worth(producer = "relay.carry", evaluation = fresh, output = u64, reads(Line, Runner, Baton),
        required, emits(Baton), rank = Runner::LEG, owner = Runner::LINE, stage = 1)]
pub struct Carry;

#[derive(WorthAction)]
#[worth(action = "relay.drop", writes(Line, Runner))]
pub struct Drop {}

worth_program! {
    pub struct Relay;
    name: "relay.core",
    entities: [Line, Runner, Baton, Flag],
    actions: [Drop],
    producers: [Signal, Carry],
    queries: [Batons],
    naming: [BatonNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The batons' names by leg, once every leg holds one.
type Names = Arc<Mutex<Vec<EntityName>>>;

fn open(names: &Names) -> Home<Relay> {
    let names = names.clone();
    Home::<Relay>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<Signal, Runner>(|r, runner, rows| {
            let line = r.field(runner, Runner::LINE)?;
            let raised = r.field(line, Line::DROPPED)?;
            rows.put(b"flag", Flag { line, raised })?;
            Ok(u64::from(raised))
        })
        .produce_rows::<Carry, Runner>(move |r, runner, rows| {
            let (line, leg) = (
                r.field(runner, Runner::LINE)?,
                r.field(runner, Runner::LEG)?,
            );
            // Every runner reads the drop, so the drop marks them all.
            let dropped = r.field(line, Line::DROPPED)?;
            let previous = leg.checked_sub(1).and_then(|at| {
                let names = names.lock().unwrap();
                names.get(usize::try_from(at).unwrap()).copied()
            });
            let relayed = match previous {
                Some(name) => matches!(
                    r.resolve_name(name, NameSelection::Exact)?,
                    ResolvedName::Retired { .. }
                ),
                None => dropped,
            };
            let baton = rows.put(b"baton", Baton { line, leg })?;
            let plan = match relayed {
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

/// Drops a line of `legs` runners whose batons all hold names, answering
/// how many evaluations the drop took once every name has retired.
fn relay(legs: u64) -> u64 {
    let names = Names::default();
    let home = open(&names);
    let who = principal(&home, "coach", OWNER);
    let s = home.session(who).unwrap();
    let (line, _) = s
        .act::<Drop, _>(Run::Fresh, who, None, |d| {
            let line = d.insert(Line { dropped: false })?;
            for leg in 0..legs {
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
    assert_eq!(batons.len(), usize::try_from(legs).unwrap());
    *names.lock().unwrap() = batons
        .iter()
        .map(|&baton| pin.name_of(baton).unwrap().unwrap())
        .collect();

    let (_, receipt) = s
        .act::<Drop, _>(Run::Fresh, who, None, |d| d.set(line, Line::DROPPED, true))
        .and_then(Acted::executed)
        .unwrap_or_else(|e| panic!("a relay down {legs} legs settles: {e:?}"));
    let pin = s.pin().unwrap();
    for name in names.lock().unwrap().iter() {
        assert!(matches!(
            pin.resolve_name(*name, NameSelection::Exact).unwrap(),
            ResolvedName::Retired { .. }
        ));
    }
    receipt.derived().evaluated
}

#[test]
fn a_retirement_relayed_down_five_ranks_settles_in_one_commit() {
    // Each later leg runs again once its predecessor's name has retired.
    assert!(relay(5) >= 5);
}

/// Every runner waits behind the flag stage when its names settle; that
/// boundary wakes none of them, so each runner the relay then wakes is
/// new progress, not a repeat charged against the feedback budget.
#[test]
fn runners_waiting_behind_an_earlier_stage_are_not_woken_by_its_names() {
    assert!(relay(10) >= 10);
}
