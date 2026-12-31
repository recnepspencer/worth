//! A retirement relayed down a ranked line: each runner's baton keeps its
//! name while the previous runner's baton does, and retires it once that
//! one has retired. Every leg wakes only once names settle, one leg per
//! settlement, so the relay advances a new runner each time and settles
//! however long the line, unlike feedback that wakes the same producers
//! again. The runners carry a stage after the line's flags are raised, so
//! the drop marks every runner before the flag stage's names settle: those
//! runners were waiting already, and that boundary woke none of them.
//! The relay may instead pass through the flags: each flag is raised once
//! the previous runner's name has retired, and each runner retires on its
//! own flag. Every leg then reaches a flag boundary that settles no names
//! and wakes no reader at all.
use super::fixture::{config, principal, OWNER};
use crate::suite::fixture::Ordinal;
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthEntity, WorthNameRole,
    WorthNamingScheme, WorthProducer, WorthQuery,
};
use worth_query_host::{
    Acted, Draft, EntityName, Error, Home, NameSelection, ResolvedName, Run, SnapshotRead,
};
use worth_query_open::{NamePlan, ProducerReads, ProducerStop, RamDisk, RamMedia};
use worth_query_ops::OpsCommittedExt;
use worth_query_ops::OpsDraftExt;
use worth_query_ops::{NameInput, NamingBatch};

#[derive(WorthEntity)]
#[worth(name = "relay.line")]
pub struct Line {
    pub dropped: bool,
}

#[derive(WorthEntity)]
#[worth(name = "relay.runner", disclosed_with = Line)]
pub struct Runner {
    pub line: EntityRef<Line>,
    pub leg: u64,
}

#[derive(WorthEntity)]
#[worth(name = "relay.baton", disclosed_with = Line, via=line, local_key=Ordinal)]
pub struct Baton {
    pub line: EntityRef<Line>,
    pub leg: u64,
}

/// Raised for every runner a stage before any baton is carried.
#[derive(WorthEntity)]
#[worth(name = "relay.flag", disclosed_with = Line, via=line, local_key=Ordinal)]
pub struct Flag {
    pub line: EntityRef<Line>,
    pub leg: u64,
    pub raised: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "relay.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(WorthNamingScheme)]
#[worth(name = "relay.batons", entity = Baton, role = Role)]
pub struct BatonNames;

#[derive(WorthQuery)]
#[worth(name = "relay.all_batons", from = Baton, public, order_by(leg))]
pub struct Batons;

#[derive(WorthQuery)]
#[worth(name = "relay.all_flags", from = Flag, public, order_by(leg))]
pub struct Flags;

/// Writes the runner's flag from the line, or from the previous runner's
/// name in a relay through the flags, naming nothing.
#[derive(WorthProducer)]
#[worth(names(BatonNames), name = "relay.signal", subject = Runner, output = u64, emits(Flag), rank = Runner::LEG, owner = Runner::LINE, reads(Line::DROPPED, Runner::{LEG, LINE}), reads_earlier(Baton::LINE))]
pub struct Signal;

/// Carries the leg's baton, named while the previous leg's name lives.
#[derive(WorthProducer)]
#[worth(names(BatonNames), name = "relay.carry", subject = Runner, output = u64, emits(Baton), rank = Runner::LEG, owner = Runner::LINE, reads(Line::DROPPED, Runner::{LEG, LINE}, Baton::LINE, Flag::RAISED))]
pub struct Carry;

#[derive(Clone, Default)]
pub struct PendingRetire(pub Arc<Mutex<Option<EntityName>>>);

#[worth_query_host::action(name = "relay.seed_line", writes(Line, Runner))]
pub fn seed_line(d: &mut Draft<'_, Relay, SeedLine>, legs: u64) -> Result<EntityRef<Line>, Error> {
    let line = d.insert(Line { dropped: false })?;
    for leg in 0..legs {
        d.insert(Runner { line, leg })?;
    }
    Ok(line)
}

#[worth_query_host::action(name = "relay.retire_baton", writes(Runner), with = PendingRetire)]
pub fn retire_baton(
    d: &mut Draft<'_, Relay, RetireBaton>,
    pending: &PendingRetire,
) -> Result<(), Error> {
    let name = pending.0.lock().unwrap().unwrap();
    let mut batch = NamingBatch::new();
    batch.retire(NameInput::Existing(name));
    d.rename::<Runner>(&batch)?;
    Ok(())
}

#[worth_query_host::action(name = "relay.core.set_line_dropped", writes(Line::DROPPED))]
pub fn set_line_dropped(
    d: &mut worth_query_host::Draft<'_, Relay, SetLineDropped>,
    row: worth_query_decl::EntityRef<Line>,
    value: bool,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Line::DROPPED, value)
}

#[worth_query_host::action(
    name = "relay.core.act_an_authored_batch_cannot_retire_a_producers_baton",
    writes(Line, Runner)
)]
pub fn act_an_authored_batch_cannot_retire_a_producers_baton(
    d: &mut worth_query_host::Draft<'_, Relay, ActAnAuthoredBatchCannotRetireAProducersBaton>,
) -> Result<worth_query_decl::EntityRef<Runner>, worth_query_host::Error> {
    let line = d.insert(Line { dropped: false })?;
    d.insert(Runner { line, leg: 0 })
}

worth_program! {
    pub struct Relay;
    name: "relay.core",



    resources: [PendingRetire],
    declare: [
        Line, Runner, Baton, Flag, Signal, Carry,
        SeedLine, RetireBaton, BatonNames, Batons, Flags,
        SetLineDropped, ActAnAuthoredBatchCannotRetireAProducersBaton
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The batons' names by leg, once every leg holds one, and the flags a
/// runner retires on, in a relay through the flags.
#[derive(Default)]
struct Legs {
    names: Vec<EntityName>,
    flags: Vec<EntityRef<Flag>>,
}

type Names = Arc<Mutex<Legs>>;

/// The previous leg's name, and leg `leg`'s flag in a relay through them.
fn leg_of(names: &Names, leg: u64) -> (Option<EntityName>, Option<EntityRef<Flag>>) {
    let (at, legs) = (usize::try_from(leg).unwrap(), names.lock().unwrap());
    let previous = at.checked_sub(1).and_then(|at| legs.names.get(at));
    (previous.copied(), legs.flags.get(at).copied())
}

fn retired(
    r: &mut ProducerReads<'_, impl worth_query_decl::lowering::ReadsNames<BatonNames>>,
    name: EntityName,
) -> Result<bool, ProducerStop> {
    let resolved = r.resolve_name::<BatonNames>(name, NameSelection::Exact)?;
    Ok(matches!(resolved, ResolvedName::Retired { .. }))
}

fn open(names: &Names, pending: PendingRetire) -> Home<Relay> {
    let signals = names.clone();
    let names = names.clone();
    worth_query_open::HomeBuilder::<Relay>::new(RamMedia::new(&RamDisk::new()), config())
        .provide(pending)
        .bind_footprint(Runner::LEG, 1, |rank| {
            worth_query_decl::lowering::Footprint::Keys(vec![rank])
        })
        .bind_row_producer::<Signal>(move |r, runner, rows| {
            let (line, leg) = (
                r.read_field(runner, Runner::LINE)?,
                r.read_field(runner, Runner::LEG)?,
            );
            let raised = match leg_of(&signals, leg) {
                (Some(previous), Some(_)) => retired(r, previous)?,
                _ => r.read_field(line, Line::DROPPED)?,
            };
            rows.put(Ordinal(0), NewFlag { leg, raised })?;
            Ok(u64::from(raised))
        })
        .bind_row_producer::<Carry>(move |r, runner, rows| {
            let (line, leg) = (
                r.read_field(runner, Runner::LINE)?,
                r.read_field(runner, Runner::LEG)?,
            );
            let relayed = match leg_of(&names, leg) {
                (_, Some(flag)) => r.read_field(flag, Flag::RAISED)?,
                // Every runner reads the drop, so the drop marks them all.
                (previous, None) => {
                    let dropped = r.read_field(line, Line::DROPPED)?;
                    match previous {
                        Some(name) => retired(r, name)?,
                        None => dropped,
                    }
                }
            };
            let baton = rows.put(Ordinal(0), NewBaton { leg })?;
            let plan = match relayed {
                true => NamePlan::retire(),
                false => NamePlan::birth::<BatonNames>(&Ordinal(i64::try_from(leg).unwrap())),
            };
            rows.name(baton, plan)?;
            Ok(leg)
        })
        .open()
        .unwrap()
        .0
}

/// Drops a line of `legs` runners whose batons all hold names, answering
/// how many evaluations the drop took once every name has retired. With
/// `flagged`, the relay passes through the flags.
fn relay(legs: u64, flagged: bool) -> u64 {
    let names = Names::default();
    let home = open(&names, PendingRetire::default());
    let who = principal(&home, "coach", OWNER);
    let s = home.session(who).unwrap();
    let (line, _) = s
        .act(Run::fresh(SeedLine { legs }))
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let batons: Vec<_> = (pin.query(Batons).unwrap().rows().iter())
        .map(|row| row.id().unwrap().id())
        .collect();
    assert_eq!(batons.len(), usize::try_from(legs).unwrap());
    let mut relayed = names.lock().unwrap();
    relayed.names = batons
        .iter()
        .map(|&baton| pin.name_of(baton).unwrap().unwrap())
        .collect();
    if flagged {
        relayed.flags = (pin.query(Flags).unwrap().rows().iter())
            .map(|row| row.id().unwrap())
            .collect();
        assert_eq!(relayed.flags.len(), batons.len());
    }
    drop(relayed);

    let (_, receipt) = s
        .act(Run::fresh(SetLineDropped {
            row: line,
            value: true,
        }))
        .and_then(Acted::executed)
        .unwrap_or_else(|e| panic!("a relay down {legs} legs settles: {e:?}"));
    let pin = s.pin().unwrap();
    for name in names.lock().unwrap().names.iter() {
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
    assert!(relay(5, false) >= 5);
}

/// Every runner waits behind the flag stage when its names settle; that
/// boundary wakes none of them, so each runner the relay then wakes is
/// new progress, not a repeat charged against the feedback budget.
#[test]
fn runners_waiting_behind_an_earlier_stage_are_not_woken_by_its_names() {
    assert!(relay(10, false) >= 10);
}

/// Each leg of a relay through the flags reaches a flag boundary that
/// settles no names and wakes no reader: such a boundary costs nothing,
/// so the relay settles however many legs it has.
#[test]
fn a_boundary_that_settles_no_names_wakes_no_reader_and_costs_nothing() {
    assert!(relay(10, true) >= 10);
}

/// Retirement has no destination holder. Admission must still check the
/// producer of the input, even when its scheme declares no split roles.
#[test]
fn an_authored_batch_cannot_retire_a_producers_baton() {
    let pending = PendingRetire::default();
    let home = open(&Names::default(), pending.clone());
    let who = principal(&home, "coach", OWNER);
    let s = home.session(who).unwrap();
    s.act(Run::fresh(ActAnAuthoredBatchCannotRetireAProducersBaton {}))
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let baton = pin.query(Batons).unwrap().rows()[0].id().unwrap();
    let name = pin.name_of(baton.id()).unwrap().unwrap();
    *pending.0.lock().unwrap() = Some(name);
    let result = s.act(Run::fresh(RetireBaton {}));
    assert!(
        matches!(result.map_err(worth_query_runtime::error_into_inner), Err(worth_query_runtime::ErrorInner::Relational(inner))
        if matches!(*inner, worth_relational::Error::UnknownName(id) if id == name.id()))
    );
    assert_eq!(s.pin().unwrap().commit(), pin.commit());
}
