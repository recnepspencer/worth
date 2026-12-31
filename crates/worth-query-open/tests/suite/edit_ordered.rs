//! A wave belongs to one action attempt. Only observations on the serial
//! path survive a caught refusal, and none of its writes survive.
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;
use worth_query_decl::lowering::WritesField;
use worth_query_decl::{worth_program, BranchAuthorization, EntityRef, RebacPolicy, ScopeKey};
use worth_query_host::{Acted, Draft, Error, GrantTarget, Home, Run, Session, SnapshotRead};
use worth_query_open::{ExecutionRequestPolicy, ManualClock, RamDisk, RamMedia};
use worth_query_ops::OpsCommittedExt;

use super::fixture::{
    clock, config, config_at, grant, part, principal, text, Drafted, Order, Part, Released,
    Supplier, EDITED_ELSEWHERE, EDITOR, OWNER, VIEWER,
};

#[derive(Clone, Default)]
pub struct OrderedHooks {
    pub(super) home: Arc<OnceLock<Home<OrderedCad>>>,
    pub(super) other_actor: Arc<OnceLock<worth_query_decl::EntityId>>,
    pub(super) clock: Arc<OnceLock<Arc<ManualClock>>>,
    pub(super) seen: Arc<Mutex<Vec<bool>>>,
    pub(super) entered: Arc<(Mutex<[usize; 3]>, Condvar)>,
    pub(super) stages: Arc<Mutex<Vec<(usize, i64)>>>,
    pub(super) first: Arc<Mutex<bool>>,
    pub(super) grant_scope: Arc<OnceLock<(worth_query_decl::EntityId, ScopeKey)>>,
}

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "cad.ordered.op")]
#[repr(u8)]
pub enum OrderedOp {
    InScope {
        scope: ScopeKey,
    } = 1,
    InsertPart {
        x: i64,
        y: i64,
    } = 2,
    SetPartX {
        part: EntityRef<Part>,
        x: i64,
    } = 3,
    SetPartY {
        part: EntityRef<Part>,
        y: i64,
    } = 4,
    InsertSupplier {
        name: worth_query_decl::BoundedString<64>,
    } = 5,
    DeleteSupplier {
        supplier: EntityRef<Supplier>,
    } = 6,
    InsertOrderOnFirstSupplier = 7,
}

#[derive(Debug, Default)]
pub struct OrderedOut {
    pub(super) parts: Vec<EntityRef<Part>>,
    pub(super) suppliers: Vec<EntityRef<Supplier>>,
    pub(super) orders: Vec<EntityRef<Order>>,
}

#[worth_query_host::action(name = "cad.ordered.edit", writes(Part, Supplier, Order))]
pub fn ordered_edit(
    d: &mut Draft<'_, OrderedCad, OrderedEdit>,
    ops: worth_query_decl::BoundedVec<OrderedOp, 4096>,
) -> Result<OrderedOut, Error> {
    let mut out = OrderedOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            OrderedOp::InScope { scope } => {
                d.in_scope(scope);
            }
            OrderedOp::InsertPart { x, y } => {
                out.parts.push(d.insert(part("flag", x, y))?);
            }
            OrderedOp::SetPartX { part, x } => d.set(part, Part::X, x)?,
            OrderedOp::SetPartY { part, y } => d.set(part, Part::Y, y)?,
            OrderedOp::InsertSupplier { name } => {
                out.suppliers.push(d.insert(Supplier {
                    name: text(name.as_str()),
                })?);
            }
            OrderedOp::DeleteSupplier { supplier } => d.delete(supplier)?,
            OrderedOp::InsertOrderOnFirstSupplier => {
                let supplier = out.suppliers[0];
                out.orders.push(d.insert(Order { supplier })?);
            }
        }
    }
    Ok(out)
}

#[derive(Debug)]
pub enum Refusal {
    Missing(usize),
    Host(Error),
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        Self::Host(error)
    }
}

#[worth_query_host::action(
    name = "cad.ordered.caught_refusal_wave",
    writes(Part),
    with = OrderedHooks
)]
pub fn caught_refusal_wave(
    d: &mut Draft<'_, OrderedCad, CaughtRefusalWave>,
    hooks: &OrderedHooks,
    rows: worth_query_decl::BoundedVec<EntityRef<Part>, 4096>,
    changed: u32,
) -> Result<(), Refusal> {
    d.set(rows.as_slice()[4], Part::Y, 8)?;
    let result = d.edit_ordered(
        &[0_usize, 1, 2],
        |view, &i| {
            let x = view.read_field(rows.as_slice()[i], Part::X)?.unwrap();
            if i == 1 && x == 0 {
                return Err(Refusal::Missing(i));
            }
            Ok(x)
        },
        |stage, value| {
            stage.set(rows.as_slice()[4], Part::Y, value + 10)?;
            Ok(())
        },
    );
    let mut seen = hooks.seen.lock().unwrap();
    match result {
        Err(Refusal::Missing(1)) => {
            assert_eq!(d.read_field(rows.as_slice()[4], Part::Y)?, Some(8));
            seen.push(false);
        }
        Ok(()) => seen.push(true),
        Err(Refusal::Host(e)) => return Err(e.into()),
        Err(e) => return Err(e),
    }
    let last_seen = *seen.last().unwrap();
    let is_first = seen.len() == 1;
    drop(seen);
    if is_first {
        let other = hooks
            .home
            .get()
            .unwrap()
            .session(*hooks.other_actor.get().unwrap())?;
        let op = if changed == 3 {
            OrderedOp::SetPartY {
                part: rows.as_slice()[1],
                y: 1,
            }
        } else {
            OrderedOp::SetPartX {
                part: rows.as_slice()[changed as usize],
                x: 1,
            }
        };
        other
            .act(Run::fresh(OrderedEdit {
                ops: worth_query_decl::BoundedVec::new(vec![op]).unwrap(),
            }))?
            .executed()?;
    }
    d.set(rows.as_slice()[4], Part::X, i64::from(last_seen))?;
    Ok(())
}

#[worth_query_host::action(
    name = "cad.ordered.disjoint_overlap_wave",
    writes(Part),
    with = OrderedHooks
)]
pub fn disjoint_overlap_wave(
    d: &mut Draft<'_, OrderedCad, DisjointOverlapWave>,
    hooks: &OrderedHooks,
    workers: u32,
) -> Result<EntityRef<Part>, Error> {
    let id = d.insert(part("link", 0, 0))?;
    d.set(id, Part::Y, 3)?;
    let entered = Arc::clone(&hooks.entered);
    let stages = Arc::clone(&hooks.stages);
    d.edit_ordered(
        &[0_usize, 1, 2],
        |v, &i| {
            let value = if i == 2 {
                v.read_field(id, Part::Y)?
            } else {
                v.read_field(id, Part::X)?
            };
            let (lock, wake) = &*entered;
            let mut counts = lock.lock().unwrap();
            counts[i] += 1;
            wake.notify_all();
            if workers == 2 && i != 1 && counts[i] == 1 {
                let (_guard, limit) = wake
                    .wait_timeout_while(counts, Duration::from_secs(5), |counts| counts[2 - i] == 0)
                    .unwrap();
                assert!(!limit.timed_out(), "two evaluations must overlap");
            }
            Ok::<_, Error>((i, value.unwrap()))
        },
        |stage, (i, value)| {
            stages.lock().unwrap().push((i, value));
            if i == 0 {
                stage.set(id, Part::Y, 7)?;
                stage.set(id, Part::Y, 3)?;
                stage.set(id, Part::X, 12)?;
            }
            if i == 1 {
                stage.set(id, Part::X, value + 1)?;
            }
            Ok(())
        },
    )?;
    Ok(id)
}

#[worth_query_host::action(name = "cad.ordered.refusal_stales_wave", writes(Part))]
pub fn refusal_stales_wave(
    d: &mut Draft<'_, OrderedCad, RefusalStalesWave>,
) -> Result<EntityRef<Part>, Error> {
    let id = d.insert(part("flag", 0, 0))?;
    d.edit_ordered(
        &[false, true],
        |view, &needs_x| {
            let value = view.read_field(id, Part::X)?.unwrap();
            if needs_x && value == 0 {
                return Err(worth_query_host::Error::not_found_entity(id.id()));
            }
            Ok(value + 1)
        },
        |stage, n| stage.set(id, Part::X, n),
    )?;
    Ok(id)
}

#[worth_query_host::action(name = "cad.ordered.stage_failure_wave", writes(Part, Order))]
pub fn stage_failure_wave(
    d: &mut Draft<'_, OrderedCad, StageFailureWave>,
    row: EntityRef<Part>,
    order: EntityRef<Order>,
    old: EntityRef<Supplier>,
    new: EntityRef<Supplier>,
) -> Result<(), Error> {
    let refused = d.edit_ordered(
        &[0_usize, 1, 2],
        |_, &i| Ok(i),
        |s, i| {
            if i == 0 {
                s.set(order, Order::SUPPLIER, new)?;
            }
            s.set(row, Part::X, 9)?;
            Err::<(), _>(Refusal::Missing(i))
        },
    );
    assert!(matches!(refused, Err(Refusal::Missing(0))));
    assert_eq!(d.read_field(order, Order::SUPPLIER)?, Some(old));
    assert_eq!(d.read_field(row, Part::X)?, Some(2));
    Ok(())
}

/// Handwritten `WritesField` outside its declaration, proving `edit_ordered`
/// rolls back its write log when caught or unwound.
#[derive(worth_query_decl::WorthAction)]
#[worth(name = "cad.ordered.stray", writes(Part::Y))]
pub struct OrderedStray {
    pub(super) row: EntityRef<Part>,
    pub(super) mode: u8,
}
impl
    WritesField<
        Part,
        <Part as worth_query_decl::lowering::GroupField<{ Part::X.position() }>>::Marker,
    > for OrderedStray
{
}

impl worth_query_host::InstalledAction<OrderedCad> for OrderedStray {
    type Output = ();
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, OrderedCad, Self>,
        input: Self,
        _resources: &(Arc<OrderedHooks>,),
    ) -> Result<(), Error> {
        let row = input.row;
        match input.mode {
            0 | 1 => {
                let catch = input.mode == 0;
                let result = d.edit_ordered(
                    &[()],
                    |_, _| Ok(()),
                    |s, ()| {
                        s.set(row, Part::X, 9)?;
                        if catch {
                            return Err(worth_query_host::Error::not_found_entity(row.id()));
                        }
                        Ok(())
                    },
                );
                if catch {
                    assert!(matches!(
                        result,
                        Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound
                    ));
                } else {
                    result?;
                }
            }
            _ => {
                let result = catch_unwind(AssertUnwindSafe(|| {
                    d.edit_ordered(
                        &[5, 6],
                        |_, &x| Ok(x),
                        |stage, x| {
                            stage.set(row, Part::X, x)?;
                            assert_ne!(x, 6, "stage stopped");
                            Ok::<_, Error>(())
                        },
                    )
                }));
                assert!(result.is_err());
                assert_eq!(d.read_field(row, Part::X)?, Some(4));
            }
        }
        Ok(())
    }
}

#[worth_query_host::action(
    name = "cad.ordered.worker_panic_wave",
    writes(Part),
    with = OrderedHooks
)]
pub fn worker_panic_wave(
    d: &mut Draft<'_, OrderedCad, WorkerPanicWave>,
    hooks: &OrderedHooks,
    input: EntityRef<Part>,
) -> Result<EntityRef<Part>, Error> {
    let id = d.insert(part("point", 4, 2))?;
    d.edit_ordered::<(), (), Error>(&[], |_, _| unreachable!(), |_, _| unreachable!())?;
    let result = d.edit_ordered(
        &[1, 2],
        |v, &i| {
            if i == 2 {
                assert_eq!(v.read_field(input, Part::X)?, Some(1), "worker stopped");
            }
            Ok(i)
        },
        |stage, x| stage.set(id, Part::X, x),
    );
    let mut first = hooks.first.lock().unwrap();
    if *first {
        assert!(matches!(
            result.map_err(worth_query_runtime::error_into_inner),
            Err(worth_query_runtime::ErrorInner::Exec(
                worth_exec::Error::WorkerPanicked { index: 1 }
            ))
        ));
        assert_eq!(d.read_field(id, Part::X)?, Some(4));
        *first = false;
        drop(first);
        let other = hooks
            .home
            .get()
            .unwrap()
            .session(*hooks.other_actor.get().unwrap())?;
        other
            .act(Run::fresh(OrderedEdit {
                ops: worth_query_decl::BoundedVec::new(vec![OrderedOp::SetPartX {
                    part: input,
                    x: 1,
                }])
                .unwrap(),
            }))?
            .executed()?;
    } else {
        drop(first);
        result?;
    }
    Ok(id)
}

#[worth_query_host::action(
    name = "cad.ordered.hidden_grant_wave",
    writes(Part),
    with = OrderedHooks
)]
pub fn hidden_grant_wave(
    d: &mut Draft<'_, OrderedCad, HiddenGrantWave>,
    hooks: &OrderedHooks,
    public: EntityRef<Part>,
    hidden: EntityRef<Part>,
) -> Result<(), Error> {
    if hooks.seen.lock().unwrap().is_empty() {
        let (actor, scope) = *hooks.grant_scope.get().unwrap();
        grant(
            hooks.home.get().unwrap(),
            ("read source", actor),
            VIEWER,
            GrantTarget::Scope(scope),
        );
    }
    let result = d.edit_ordered(
        &[hidden],
        |v, &row| {
            assert!(matches!(
                v.read_field(public, Part::COST),
                Err(ref e) if e.code() == "HOST_WITHHELD"
            ));
            Ok(v.read_field(row, Part::X)?.unwrap())
        },
        |s, x| s.set(public, Part::Y, x),
    );
    match result {
        Err(ref __e) if __e.not_found() == Some(hidden.id()) => {
            hooks.seen.lock().unwrap().push(false);
            d.set(public, Part::Y, -1)
        }
        Ok(()) => {
            hooks.seen.lock().unwrap().push(true);
            Ok(())
        }
        Err(other) => Err(other),
    }
}

#[worth_query_host::action(
    name = "cad.ordered.lean_field_wave",
    writes(Part),
    with = OrderedHooks
)]
pub fn lean_field_wave(
    d: &mut Draft<'_, OrderedCad, LeanFieldWave>,
    hooks: &OrderedHooks,
    rows: worth_query_decl::BoundedVec<EntityRef<Part>, 4096>,
    script: worth_query_decl::BoundedVec<u64, 4096>,
    racing: Option<u64>,
) -> Result<(), Error> {
    let answer = d.edit_ordered(
        script.as_slice(),
        |v, &key| {
            let row = rows.as_slice()[key as usize];
            match v.read_field(row, Part::X)? {
                Some(1) => Ok(key + 10),
                _ if key == 7 => Err(worth_query_host::Error::not_found_entity(row.id())),
                _ => Ok(key),
            }
        },
        |s, proposal| {
            let actual = if proposal == 5 { 6 } else { proposal };
            s.set(rows.as_slice()[actual as usize], Part::X, 1)
        },
    );
    let mut first = hooks.first.lock().unwrap();
    if *first {
        if script.as_slice().contains(&7) {
            assert!(
                matches!(answer, Err(ref __e) if __e.not_found() == Some(rows.as_slice()[7].id()))
            );
        } else {
            answer?;
        }
        *first = false;
        drop(first);
        if let Some(key) = racing {
            let other = hooks
                .home
                .get()
                .unwrap()
                .session(*hooks.other_actor.get().unwrap())?;
            other
                .act(Run::fresh(OrderedEdit {
                    ops: worth_query_decl::BoundedVec::new(vec![OrderedOp::SetPartX {
                        part: rows.as_slice()[key as usize],
                        x: 1,
                    }])
                    .unwrap(),
                }))?
                .executed()?;
        }
    } else {
        drop(first);
    }
    d.set(rows.as_slice()[0], Part::Y, 1)
}

#[worth_query_host::action(
    name = "cad.ordered.expired_read_wave",
    writes(Part),
    with = OrderedHooks
)]
pub fn expired_read_wave(
    d: &mut Draft<'_, OrderedCad, ExpiredReadWave>,
    hooks: &OrderedHooks,
    input: EntityRef<Part>,
    output: EntityRef<Part>,
) -> Result<(), Error> {
    d.edit_ordered(
        &[input],
        |v, &id| v.read_field(id, Part::X),
        |s, x| s.set(output, Part::X, x.unwrap()),
    )?;
    hooks
        .clock
        .get()
        .unwrap()
        .advance(Duration::from_secs(10))
        .unwrap();
    Ok(())
}

worth_program! {
    pub struct OrderedCad;
    name: "cad.ordered",
    resources: [OrderedHooks],
    declare: [
        Part,
        Drafted,
        Released,
        Supplier,
        Order,
        OrderedEdit,
        CaughtRefusalWave,
        DisjointOverlapWave,
        RefusalStalesWave,
        StageFailureWave,
        OrderedStray,
        WorkerPanicWave,
        HiddenGrantWave,
        LeanFieldWave,
        ExpiredReadWave,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub(super) fn open_ordered(
    workers: usize,
    hooks: OrderedHooks,
    custom_clock: Option<Arc<ManualClock>>,
) -> Home<OrderedCad> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    let cfg = match custom_clock {
        Some(c) => {
            let _ = hooks.clock.set(c.clone());
            config_at(c).workers(policy)
        }
        None => {
            let c = clock();
            let _ = hooks.clock.set(c.clone());
            config().workers(policy)
        }
    };
    let home =
        worth_query_open::HomeBuilder::<OrderedCad>::new(RamMedia::new(&RamDisk::new()), cfg)
            .provide(hooks.clone())
            .open()
            .unwrap()
            .0;
    let _ = hooks.home.set(home.clone());
    home
}

pub(super) fn editors(workers: usize) -> (Session<OrderedCad>, OrderedHooks) {
    let hooks = OrderedHooks::default();
    let home = open_ordered(workers, hooks.clone(), None);
    let actor = principal(&home, "writer", EDITOR);
    let _ = hooks.other_actor.set(actor);
    (home.session(actor).unwrap(), hooks)
}

#[test]
fn caught_refusal_rechecks_only_the_observed_prefix_at_publication() {
    for (changed, attempts) in [(0_u32, 2), (1, 2), (2, 1), (3, 1)] {
        let (editor, hooks) = editors(2);
        let (seeded, _) = editor
            .act(Run::fresh(OrderedEdit {
                ops: worth_query_decl::BoundedVec::new(
                    (0..5)
                        .map(|_| OrderedOp::InsertPart { x: 0, y: 0 })
                        .collect(),
                )
                .unwrap(),
            }))
            .and_then(Acted::executed)
            .unwrap();
        let rows = seeded.parts;
        let (_, commit) = editor
            .act(Run::fresh(CaughtRefusalWave {
                rows: worth_query_decl::BoundedVec::new(rows.clone()).unwrap(),
                changed,
            }))
            .unwrap()
            .executed()
            .unwrap();
        assert_eq!(commit.attempts(), attempts);
        assert_eq!(hooks.seen.lock().unwrap().len(), usize::from(attempts));
        let landed = editor.pin().unwrap().view(rows[4]).unwrap();
        assert_eq!(
            (landed.x, landed.y),
            if changed == 1 { (1, 10) } else { (0, 8) }
        );
    }
}

#[test]
fn disjoint_fields_overlap_and_only_reads_of_real_changes_retry() {
    for workers in [1_u32, 2] {
        let (editor, hooks) = editors(workers as usize);
        let (id, commit) = editor
            .act(Run::fresh(DisjointOverlapWave { workers }))
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(*hooks.stages.lock().unwrap(), [(0, 0), (1, 12), (2, 3)]);
        assert_eq!(*hooks.entered.0.lock().unwrap(), [1, workers as usize, 1]);
        assert_eq!(commit.attempts(), 1);
        let pin = editor.pin().unwrap();
        assert_eq!(commit.commit(), Some(pin.commit()));
        let row = pin.view(id).unwrap();
        assert_eq!((row.x, row.y), (13, 3));
    }
}

#[test]
fn a_refusal_stales_when_the_accepted_prefix_supplies_the_field() {
    let (editor, _) = editors(2);
    let (id, _) = editor
        .act(Run::fresh(RefusalStalesWave {}))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(editor.pin().unwrap().view(id).unwrap().x, 2);
}

#[test]
fn caught_stage_failure_restores_reference_edges_home_writes_and_declarations() {
    let hooks = OrderedHooks::default();
    let home = open_ordered(2, hooks, None);
    let who = principal(&home, "owner", OWNER);
    let editor = home.session(who).unwrap();
    let (seeded, _) = editor
        .act(Run::fresh(OrderedEdit {
            ops: worth_query_decl::BoundedVec::new(vec![
                OrderedOp::InsertSupplier { name: text("old") },
                OrderedOp::InsertSupplier { name: text("new") },
                OrderedOp::InsertPart { x: 2, y: 3 },
                OrderedOp::InsertOrderOnFirstSupplier,
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let (old, new, row, order) = (
        seeded.suppliers[0],
        seeded.suppliers[1],
        seeded.parts[0],
        seeded.orders[0],
    );
    let before = editor.pin().unwrap().commit();
    editor
        .act(Run::fresh(StageFailureWave {
            row,
            order,
            old,
            new,
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(editor.pin().unwrap().commit(), before);
    editor
        .act(Run::fresh(OrderedEdit {
            ops: worth_query_decl::BoundedVec::new(vec![OrderedOp::DeleteSupplier {
                supplier: new,
            }])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    // Stray has a handwritten WritesField impl outside its declaration.
    // A leaked log would fail confinement even though nothing survived.
    for catch in [true, false] {
        let answer = editor
            .act(Run::fresh(OrderedStray {
                row,
                mode: u8::from(!catch),
            }))
            .and_then(Acted::executed);
        if catch {
            answer.unwrap();
        } else {
            assert!(matches!(answer, Err(ref e) if e.code() == "HOST_UNDECLARED_WRITE"));
        }
    }
}

#[test]
fn caught_worker_panic_rolls_back_and_still_fences_its_deciding_read() {
    let (editor, hooks) = editors(2);
    *hooks.first.lock().unwrap() = true;
    let (seeded, _) = editor
        .act(Run::fresh(OrderedEdit {
            ops: worth_query_decl::BoundedVec::new(vec![OrderedOp::InsertPart { x: 0, y: 0 }])
                .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let input = seeded.parts[0];
    let (id, commit) = editor
        .act(Run::fresh(WorkerPanicWave { input }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(commit.attempts(), 2);
    assert_eq!(editor.pin().unwrap().view(id).unwrap().x, 2);
}

#[test]
fn a_caught_stage_panic_discards_the_prefix_and_its_write_log() {
    let (editor, _) = editors(2);
    let (seeded, _) = editor
        .act(Run::fresh(OrderedEdit {
            ops: worth_query_decl::BoundedVec::new(vec![OrderedOp::InsertPart { x: 4, y: 2 }])
                .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let row = seeded.parts[0];
    let before = editor.pin().unwrap().commit();
    editor
        .act(Run::fresh(OrderedStray { row, mode: 2 }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(editor.pin().unwrap().commit(), before);
}

mod conformance;
mod linked;

#[test]
fn hidden_and_withheld_fields_use_the_opening_authority_and_a_grant_forces_retry() {
    use worth_query_decl::Ability;
    let hooks = OrderedHooks::default();
    let home = open_ordered(2, hooks.clone(), None);
    let who = principal(&home, "owner", OWNER);
    let owner = home.session(who).unwrap();
    let scope = EDITED_ELSEWHERE[0];
    grant(
        &home,
        ("owner scope", who),
        OWNER,
        GrantTarget::Scope(scope),
    );
    let (seeded, _) = owner
        .act(Run::fresh(OrderedEdit {
            ops: worth_query_decl::BoundedVec::new(vec![
                OrderedOp::InsertPart { x: 1, y: 0 },
                OrderedOp::InScope { scope },
                OrderedOp::InsertPart { x: 42, y: 0 },
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let (public, hidden) = (seeded.parts[0], seeded.parts[1]);
    let actor = principal(&home, "limited", &[Ability::Read, Ability::Write]);
    let _ = hooks.grant_scope.set((actor, scope));
    let editor = home.session(actor).unwrap();
    let (_, commit) = editor
        .act(Run::fresh(HiddenGrantWave { public, hidden }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(*hooks.seen.lock().unwrap(), [false, true]);
    assert_eq!(commit.attempts(), 2);
    assert_eq!(owner.pin().unwrap().view(public).unwrap().y, 42);
}
