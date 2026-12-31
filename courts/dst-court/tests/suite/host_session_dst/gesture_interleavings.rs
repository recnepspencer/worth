//! Two Homes differ only in private edits while both parents have an
//! open gesture. The visible transcript includes the actual deliveries.
use super::super::governed_home::{LIFECYCLE, OPEN, ROWS, SEALED};
use super::program::{Ledger, HOME};
use super::run_matrix;
use dst_court::{Matrix, Rng};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use worth_query_decl::lowering::WorthEffect;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityId, EntityRef, RebacPolicy, Rights, Timestamp,
    WorthAction, WorthBinaryValue, WorthEntity, WorthRecord,
};
use worth_query_host::{
    Acted, BranchId, Draft, Error, Grant, GrantTarget, Home, LeaseGrant, Occurrence, Run,
    ScheduledAction, Session, Side, SnapshotRead, Tick, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::OpsDraftAdvancedExt;
use worth_query_ops::OpsDraftExt;
use worth_query_ops::OpsSessionExt;
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::{DriverOutcome, ReconcileOutcome, Temporal};

#[derive(WorthEntity)]
#[worth(name = "dst.agent", principal)]
pub struct Agent {
    pub number: i64,
}

#[derive(WorthRecord)]
#[worth(name = "dst.progress", key(slot))]
pub struct Progress {
    pub slot: i64,
    pub value: i64,
}

#[worth_query_host::action(name = "dst.office_insert_ledger", writes(Ledger))]
pub fn office_insert_ledger(
    d: &mut Draft<'_, Office, OfficeInsertLedger>,
    private: bool,
    amount: i64,
) -> Result<EntityRef<Ledger>, Error> {
    d.in_scope(if private { SEALED } else { OPEN })
        .insert(Ledger { amount })
}

#[worth_query_host::action(name = "dst.office_set_ledger", writes(Ledger::AMOUNT))]
pub fn office_set_ledger(
    d: &mut Draft<'_, Office, OfficeSetLedger>,
    row: EntityRef<Ledger>,
    amount: i64,
) -> Result<(), Error> {
    d.set(row, Ledger::AMOUNT, amount)
}

#[worth_query_host::action(name = "dst.office_delete_ledger", writes(Ledger))]
pub fn office_delete_ledger(
    d: &mut Draft<'_, Office, OfficeDeleteLedger>,
    row: EntityRef<Ledger>,
) -> Result<(), Error> {
    d.delete(row)
}

#[worth_query_host::action(name = "dst.office_edit_and_insert", writes(Ledger))]
pub fn office_edit_and_insert(
    d: &mut Draft<'_, Office, OfficeEditAndInsert>,
    row: EntityRef<Ledger>,
    set_amount: i64,
    insert_amount: i64,
) -> Result<EntityRef<Ledger>, Error> {
    d.set(row, Ledger::AMOUNT, set_amount)?;
    d.insert(Ledger {
        amount: insert_amount,
    })
}

#[worth_query_host::action(name = "dst.office_place_agent", writes(Agent))]
pub fn office_place_agent(
    d: &mut Draft<'_, Office, OfficePlaceAgent>,
    who_bytes: [u8; 16],
    number: i64,
) -> Result<EntityRef<Agent>, Error> {
    d.place_principal(EntityId::from_le_bytes(who_bytes), Agent { number })
}

#[worth_query_host::action(name = "dst.office_put_progress", writes(Progress))]
pub fn office_put_progress(
    d: &mut Draft<'_, Office, OfficePutProgress>,
    slot: i64,
    value: i64,
) -> Result<(), Error> {
    d.put_record(Progress { slot, value })
}

#[worth_query_host::action(name = "dst.office_setup_durable", writes(Ledger, Progress))]
pub fn office_setup_durable(
    d: &mut Draft<'_, Office, OfficeSetupDurable>,
    who_bytes: [u8; 16],
) -> Result<LeaseGrant, Error> {
    let who = EntityId::from_le_bytes(who_bytes);
    d.put_record(Progress { slot: 1, value: 77 })?;
    d.schedule::<PublishScheduled>(b"deliver", Temporal::AtOrAfter(Tick::ZERO))?;
    d.acquire_lease(who, who, None, Duration::from_secs(30))
}

#[worth_query_host::action(name = "dst.publish", writes(Ledger), effect = external)]
pub fn publish(d: &mut Draft<'_, Office, Publish>, id: u64) -> Result<(), Error> {
    d.send(&Message { id })?;
    Ok(())
}

#[derive(WorthAction)]
#[worth(name = "dst.publish_scheduled", writes(Ledger), effect = external)]
pub struct PublishScheduled {}

impl ScheduledAction<Office> for PublishScheduled {
    fn apply_scheduled(
        d: &mut Draft<'_, Office, Self>,
        _: &Occurrence,
        _: &(),
    ) -> Result<(), Error> {
        d.send(&Message { id: 2 })?;
        Ok(())
    }
}

worth_program! {
    pub struct Office;
    name: "dst.office",
    version: 1,
    declare: [
        Ledger,
        Agent,
        OfficeInsertLedger,
        OfficeSetLedger,
        OfficeDeleteLedger,
        OfficeEditAndInsert,
        OfficePlaceAgent,
        OfficePutProgress,
        OfficeSetupDurable,
        Publish,
        PublishScheduled,
        Progress,
        Message,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(WorthBinaryValue)]
#[worth(name = "dst.message")]
pub struct Message {
    id: u64,
}

impl ::worth_query_decl::__macro::WorthDeclaration for Message {
    type Kind = ::worth_query_decl::lowering::Effect;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Effect(
            ::worth_query_decl::lowering::EffectDecl::of::<Self>(),
        );
}
impl WorthEffect for Message {
    const DESTINATION: u64 = 44;
    const OPERATION: u64 = 2;
}
pub(super) fn team(home: &Home<Office>, label: &str, private: bool) -> Session<Office> {
    let id = home
        .govern(|tx| tx.set_principal(label.as_bytes(), true))
        .map(|(answer, _)| answer)
        .expect("register");
    for (name, target, rights) in [
        (
            "main",
            GrantTarget::Branch(MAIN),
            [LIFECYCLE, ROWS].concat(),
        ),
        ("open", GrantTarget::Scope(OPEN), ROWS.to_vec()),
        ("private", GrantTarget::Scope(SEALED), ROWS.to_vec()),
    ] {
        if !private && name == "private" {
            continue;
        }
        let key = worth_query_host::grant_named(format!("{label}-{name}").as_bytes());
        home.govern(|tx| tx.grant(&Grant::allow(key, id, Rights::of(&rights), target)))
            .map(|_| ())
            .expect("grant");
    }
    home.session(id).expect("session")
}

pub(super) fn insert(s: &Session<Office>, private: bool, amount: i64) -> EntityRef<Ledger> {
    s.act(Run::fresh(OfficeInsertLedger { private, amount }))
        .and_then(Acted::executed)
        .expect("insert")
        .0
}

pub(super) fn set(s: &Session<Office>, row: EntityRef<Ledger>, amount: i64) {
    s.act(Run::fresh(OfficeSetLedger { row, amount }))
        .and_then(Acted::executed)
        .expect("edit");
}

pub(super) fn amount(s: &Session<Office>, row: EntityRef<Ledger>) -> i64 {
    s.pin().expect("pin").view(row).expect("row").amount
}

pub(super) fn merge(s: &Session<Office>, branch: BranchId) {
    s.branches()
        .merge_branch(branch, None, None)
        .expect("merge");
}

/// The merge disputes exactly one field, and says so even to a session that
/// may not see the private rows on its target. Then `side` settles it.
fn settle(s: &Session<Office>, branch: BranchId, side: Side) {
    let branches = s.branches();
    let disputed = branches.merge_branch(branch, None, None);
    refused_once(disputed);
    let mut review = branches
        .review(worth_query_host::ReviewTarget::Merge(branch))
        .expect("preview");
    assert_eq!(review.conflicts().len(), 1);
    let field = review.conflicts()[0].clone();
    review
        .resolve(&field, side)
        .expect("choose the disputed field");
    assert!(matches!(
        review.commit(None, None).expect("settled merge"),
        worth_query_host::LandingOutcome::Landed { .. }
    ));
}

fn refused_once<T: std::fmt::Debug>(result: Result<T, Error>) {
    assert!(
        matches!(&result, Err(e) if e.code() == "REL_MERGE_CONFLICTS"),
        "{result:?}"
    );
}

pub(super) fn hidden(b: &Session<Office>, count: usize) -> Vec<EntityRef<Ledger>> {
    let mut rows = Vec::new();
    for n in 0..count {
        let row = insert(b, true, n as i64);
        b.act(Run::fresh(OfficeSetLedger {
            row,
            amount: 500 + n as i64,
        }))
        .and_then(Acted::executed)
        .expect("private edit");
        if n % 3 == 2 {
            b.act(Run::fresh(OfficeDeleteLedger { row }))
                .and_then(Acted::executed)
                .expect("private delete");
        } else {
            rows.push(row);
        }
    }
    rows
}

fn durable(home: &Home<Office>, s: &Session<Office>, clock: &ManualClock) -> Vec<(BranchId, u64)> {
    let who = s.principal();
    let (send, events) = mpsc::channel();
    let probe = send.clone();
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(home)
        .on_effect::<Message>(move |dispatch, msg| {
            send.send((dispatch.origin(), msg.id)).expect("delivery");
            Ok(DriverOutcome::Uncertain)
        })
        .on_reconcile::<Message>(move |question, msg| {
            probe
                .send((question.origin(), msg.id + 10))
                .expect("reconciliation");
            Ok(ReconcileOutcome::Confirmed)
        })
        .on_schedule::<PublishScheduled>()
        .on_error(|error| panic!("worker: {error:?}"))
        .build()
        .expect("worker");
    let lease = s
        .act(Run::fresh(OfficeSetupDurable {
            who_bytes: who.to_le_bytes(),
        }))
        .and_then(Acted::executed)
        .expect("parent record, schedule and lease")
        .0;
    s.act(Run::fresh(Publish { id: 1 }))
        .and_then(Acted::executed)
        .expect("parent send");
    worker.drain_due().expect("fire and send");
    clock
        .advance(Duration::from_secs(1))
        .expect("probe deadline");
    worker.wake();
    worker.drain_due().expect("probe");
    assert_eq!(
        s.pin().and_then(|pin| pin.lease(who)).expect("lease"),
        Some(lease)
    );
    let row = s
        .record::<Progress>(&1)
        .expect("progress")
        .expect("written");
    assert_eq!(row.decode().expect("read").value, 77);
    let mut seen: Vec<_> = events.try_iter().collect();
    seen.sort();
    assert_eq!(seen, [(MAIN, 1), (MAIN, 2), (MAIN, 11), (MAIN, 12)]);
    seen
}

fn office(clock: &Arc<ManualClock>) -> Home<Office> {
    office_on(&RamDisk::new(), clock)
}

pub(super) fn office_on(disk: &RamDisk, clock: &Arc<ManualClock>) -> Home<Office> {
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([4; 32]))
        .birth_key(crate::suite::birth_key());
    worth_query_open::HomeBuilder::<Office>::new(RamMedia::new(disk), config)
        .open()
        .expect("open")
        .0
}

pub(super) fn manual() -> Arc<ManualClock> {
    Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)))
}

/// Both sides of a criss-cross settle one field their own way. `lead` is
/// how many commits main runs ahead: at zero the two writes share a stamp,
/// and only the merges' own clock tells the join they ever differed.
fn criss_cross(lead: usize, count: usize, last: i64) -> i64 {
    let home = office(&manual());
    let a = team(&home, "writer", false);
    let b = team(&home, "custodian", true);
    let shared = insert(&a, false, 10);
    let feature = a.branches().create("feature").expect("fork");
    let named = home.session(a.principal()).expect("named");
    named.branches().switch(feature).expect("feature");
    for n in 0..lead {
        insert(&a, false, n as i64);
    }
    set(&a, shared, 55);
    set(&named, shared, 66);
    let left = a.branches().create("left").expect("freeze main");
    hidden(&b, count);
    settle(&a, feature, Side::Target);
    settle(&named, left, Side::Target);
    assert_eq!((amount(&a, shared), amount(&named, shared)), (55, 66));
    settle(&a, feature, Side::Source);
    assert_eq!(amount(&a, shared), 66);
    set(&named, shared, last);
    merge(&a, feature);
    amount(&a, shared)
}

#[test]
fn a_criss_cross_join_never_mistakes_one_choice_for_the_other() {
    run_matrix(
        &Matrix::new("criss_cross_clock", 4, 4),
        |seed, steps, trace| {
            let mut rng = Rng::new(seed);
            for step in 0..steps {
                let lead = if step == 0 { 0 } else { rng.index(4) };
                let count = 1 + rng.index(5);
                let last = 100 + rng.index(50) as i64;
                trace.op(step, format!("main leads {lead}, hidden={count}"));
                assert_eq!(criss_cross(lead, 0, last), last);
                assert_eq!(criss_cross(lead, count, last), last);
            }
        },
    );
}

fn run(count: usize, adopt_first: bool, early_worker: bool) -> (Vec<i64>, Vec<(BranchId, u64)>) {
    let clock = manual();
    let home = office(&clock);
    let a = team(&home, "writer", false);
    let b = team(&home, "custodian", true);
    let peer = home.session(a.principal()).expect("live peer");
    a.act(Run::fresh(OfficePlaceAgent {
        who_bytes: a.principal().to_le_bytes(),
        number: 1,
    }))
    .and_then(Acted::executed)
    .expect("place lease subject");
    let shared = insert(&a, false, 10);
    let feature = a.branches().create("feature").expect("fork");
    let named = home.session(a.principal()).expect("named");
    named.branches().switch(feature).expect("feature");
    let gesture = a.begin_gesture().expect("main gesture");
    let child = named.begin_gesture().expect("named gesture");
    let pending = gesture
        .act(Run::fresh(OfficeInsertLedger {
            private: false,
            amount: 11,
        }))
        .and_then(Acted::executed)
        .expect("gesture write")
        .0;
    let side = child
        .act(Run::fresh(OfficeInsertLedger {
            private: false,
            amount: 22,
        }))
        .and_then(Acted::executed)
        .expect("named gesture write")
        .0;
    assert!(gesture.act(Run::fresh(Publish { id: 3 })).is_err());
    assert!(child
        .act(Run::fresh(OfficePutProgress { slot: 1, value: 0 }))
        .is_err());
    let events = early_worker.then(|| durable(&home, &peer, &clock));
    let private = hidden(&b, count);
    let public = insert(&peer, false, 33);
    let events = events.unwrap_or_else(|| durable(&home, &peer, &clock));
    child.adopt(None).expect("named adoption");
    if adopt_first {
        gesture.adopt(None).expect("adopt before merge");
    } else {
        merge(&a, feature);
        gesture.adopt(None).expect("adopt after merge");
    }
    // An adoption that conflicts is refused, and counted, without
    // charging its author for the private rows main gained meanwhile.
    let clash = a.begin_gesture().expect("clashing gesture");
    clash
        .act(Run::fresh(OfficeSetLedger {
            row: shared,
            amount: 12,
        }))
        .and_then(Acted::executed)
        .expect("gesture edit");
    hidden(&b, count);
    set(&peer, shared, 55);
    refused_once(clash.adopt(None));
    assert_eq!(amount(&a, shared), 55);
    // Freeze the two parents, then merge each into the opposite branch
    // before joining those two merge commits (two maximal common bases).
    let extra = insert(&named, false, 44);
    set(&named, shared, 66);
    let right = named.branches().create("right").expect("freeze feature");
    b.branches().switch(feature).expect("switch");
    settle(&b, MAIN, Side::Target);
    b.branches().switch(MAIN).expect("return");
    settle(&a, right, Side::Target);
    assert_eq!((amount(&a, shared), amount(&named, shared)), (55, 66));
    // Each side kept its own value at a fresh stamp, so neither choice
    // passes for the base's: the join has to ask again.
    settle(&b, feature, Side::Source);
    // An edit made after the join is the only change left to land.
    set(&named, shared, 77);
    merge(&a, feature);
    assert_eq!(amount(&a, shared), 77);
    let view = a.pin().expect("public view");
    let values: Vec<_> = [pending, side, public, extra]
        .map(|row| view.view(row).expect("public row").amount)
        .into();
    assert_eq!(values, [11, 22, 33, 44]);
    for row in private {
        assert!(!view.exists(row).expect("hidden"));
        let value = b
            .pin()
            .expect("private view")
            .view(row)
            .expect("intact")
            .amount;
        assert!(value >= 500);
        let attempt = a.act(Run::fresh(OfficeSetLedger { row, amount: value }));
        assert!(
            matches!(attempt, Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound)
        );
    }
    (values, events)
}

#[test]
fn parent_work_and_landings_ignore_unrelated_private_rows() {
    run_matrix(
        &Matrix::new("parent_work_and_landings", 6, 2),
        |seed, steps, trace| {
            let mut rng = Rng::new(seed);
            let first = rng.chance(1, 2);
            for step in 0..steps {
                let adopt = first == (step == 0);
                let early = rng.chance(1, 2);
                let count = 3 + rng.index(5);
                trace.op(
                    step,
                    format!("adopt first={adopt}, worker early={early}, hidden={count}"),
                );
                assert_eq!(run(0, adopt, early), run(count, adopt, early));
            }
        },
    );
}
