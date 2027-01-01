//! A producer that catches the stop of the work or the reads it was lent,
//! and answers as though nothing happened, still ends its commit with that
//! stop. The head, the unique claims, the index and the memos stay as they
//! were, and the same write lands once nothing stops it.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use worth_relational::ProducerDefect;

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthBinaryValue, WorthEntity,
    WorthIndex, WorthProducer,
};
use worth_query_host::{ChargedBytes, Draft, Error, ExecutionStop, Home, Session};
use worth_query_open::{ExecutionRequestPolicy, ProducerReads, ProducerStop, RamDisk, RamMedia};
use worth_query_ops::CancellationSource;

use super::fixture::{budget, config, principal, Ordinal, EDITOR};
use super::one_job::AskOnce;

#[derive(WorthEntity)]
#[worth(name = "freight.lot", unique(code))]
pub struct Lot {
    pub code: u64,
    pub crates: u64,
    pub routes: BTreeSet<u64>,
}

#[derive(WorthIndex)]
#[worth(name = "freight.by_route", on = Lot, each(routes))]
pub struct ByRoute;

// Impact reports expose declared row fields. Give Weigh a visible result
// so the historical read can distinguish a reconstructed graph from an empty one.
#[derive(WorthEntity)]
#[worth(name = "freight.weight", disclosed_with = Lot, via = lot, local_key = Ordinal)]
pub struct Weight {
    pub lot: EntityRef<Lot>,
    pub mass: u64,
}

#[derive(WorthProducer)]
#[worth(name = "freight.weigh", subject = Lot, output = u64, reads(Lot::CRATES), emits(Weight))]
pub struct Weigh;

#[derive(WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "freight.shipment")]
#[repr(u8)]
pub enum Shipment {
    Every = 1,
}

/// A memoized total over every lot.
#[worth_query_decl::question(name = "freight.manifest", question = Shipment, output = u64,)]
pub struct Manifest;

#[worth_query_decl::listing(name = "freight.lots", from = Lot, public, order_by(code))]
pub struct Lots;

#[worth_query_host::action(name = "freight.load_lot", writes(Lot))]
pub fn load_lot(
    draft: &mut Draft<'_, Freight, LoadLot>,
    code: u64,
    crates: u64,
) -> Result<EntityRef<Lot>, Error> {
    draft.insert(Lot {
        code,
        crates,
        routes: BTreeSet::from([ROUTE]),
    })
}

#[worth_query_host::action(name = "freight.load_pair", writes(Lot))]
pub fn load_pair(
    draft: &mut Draft<'_, Freight, LoadPair>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Lot>, 65536>, Error> {
    let rows = [1, 2]
        .into_iter()
        .map(|code| {
            draft.insert(Lot {
                code,
                crates: code,
                routes: BTreeSet::from([ROUTE]),
            })
        })
        .collect::<Result<Vec<EntityRef<Lot>>, Error>>()?;
    Ok(worth_query_decl::BoundedVec::new(rows)?)
}

worth_program! {
    pub struct Freight;
    name: "freight.program",


    declare: [ByRoute, Lot, Weight, Weigh, LoadLot, LoadPair, Lots, Manifest],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The route every lot goes by.
const ROUTE: u64 = 7;
/// Far more than settling a lot spends, and less than [`EXCESS`].
const CEILING: u64 = 1 << 20;
const EXCESS: u64 = 1 << 40;

/// Where the producer meets a stop it then hides.
#[derive(Clone, Copy, Debug)]
enum Caught {
    Charge,
    Nested,
    Mapped,
    Read,
    /// A cancellation nobody asks the work about.
    Unasked,
    /// An overcharge, with a cancellation right behind it.
    ChargeThenRead,
    /// No stop of the request: a scope's own, handled.
    Scope,
    /// The same, passed on as though it were the request's.
    EscapedScope,
}

type Script = Arc<Mutex<Option<(Caught, CancellationSource)>>>;

/// Meets the stop `caught` names. What it returns is what the producer goes
/// on with; every stop of the request is hidden here.
fn meet(
    reads: &mut ProducerReads<'_, Weigh>,
    lot: EntityRef<Lot>,
    caught: Caught,
    stop: &CancellationSource,
) -> Result<(), ProducerStop> {
    let over = |work: &worth_query_host::Work| work.charge(EXCESS, ChargedBytes::ZERO);
    match caught {
        Caught::Charge => {
            let hidden = reads.with_work(|_, work| {
                assert!(over(work).is_err());
                Ok(())
            });
            assert!(hidden.is_err(), "leaving the work tells its stop");
        }
        Caught::Nested => {
            let hidden = reads.with_work(|reads, _| {
                let _ = reads.with_work(|_, work| Ok(over(work)?));
                assert!(
                    reads.with_work(|_, _| Ok(())).is_err(),
                    "no work is lent again"
                );
                Ok(())
            });
            assert!(hidden.is_err());
        }
        Caught::Mapped => {
            let _ = reads.with_work(|_, work| {
                let children = work.map_ordered(&[1, EXCESS, 2], |child, &units| {
                    child.charge(units, ChargedBytes::ZERO)?;
                    Ok::<_, worth_exec::Error>(units)
                });
                assert!(children.is_err());
                Ok(())
            });
        }
        Caught::Read => {
            let hidden = reads.with_work(|reads, work| {
                stop.cancel();
                assert!(work.checkpoint().is_err());
                assert!(reads.read_field(lot, Lot::CRATES).is_err());
                Ok(())
            });
            assert!(hidden.is_err());
            assert!(reads.read_field(lot, Lot::CRATES).is_err());
        }
        Caught::Unasked => stop.cancel(),
        Caught::ChargeThenRead => {
            let _ = reads.with_work(|_, work| Ok(over(work)?));
            stop.cancel();
            assert!(reads.read_field(lot, Lot::CRATES).is_err());
        }
        Caught::Scope | Caught::EscapedScope => {
            let ended = reads.with_work(|_, work| {
                let scope = work.nested(budget(2, 1), |scope| scope.charge(3, ChargedBytes::ZERO));
                assert!(scope.is_err());
                if matches!(caught, Caught::EscapedScope) {
                    scope?;
                }
                Ok(())
            });
            if matches!(caught, Caught::EscapedScope) {
                assert!(ended.is_err());
            } else {
                ended?;
            }
        }
    }
    Ok(())
}

struct World {
    _home: Home<Freight>,
    session: Session<Freight>,
    script: Script,
    totals: Arc<AtomicU64>,
}

fn world(workers: usize) -> World {
    let script = Script::default();
    let told = script.clone();
    let totals = Arc::<AtomicU64>::default();
    let counted = totals.clone();
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    let (home, _) = worth_query_open::HomeBuilder::<Freight>::new(
        RamMedia::new(&RamDisk::new()),
        config().workers(policy),
    )
    .bind_row_producer::<Weigh>(move |reads, lot, _| {
        let crates = reads.read_field(lot, Lot::CRATES)?;
        let armed = told.lock().unwrap().clone();
        if let Some((caught, stop)) = armed {
            meet(reads, lot, caught, &stop)?;
        }
        Ok(crates * 3)
    })
    .bind_recipe::<Manifest>(move |c, Shipment::Every| {
        counted.fetch_add(1, Ordering::SeqCst);
        let mut sum = 0;
        for lot in c.query(Lots)?.rows() {
            sum += c.view(lot.id()?)?.crates;
        }
        Ok(sum)
    })
    .open()
    .unwrap();
    let session = home.session(principal(&home, "keeper", EDITOR)).unwrap();
    World {
        _home: home,
        session,
        script,
        totals,
    }
}

impl World {
    fn load(&self, code: u64, caught: Option<Caught>) -> Result<EntityRef<Lot>, Error> {
        let stop = CancellationSource::new();
        *self.script.lock().unwrap() = caught.map(|caught| (caught, stop.clone()));
        let landed = self.session.execute(
            &self
                .session
                .plan(LoadLot { code, crates: 5 })
                .unwrap()
                .limit_settlement(budget(CEILING, 1 << 20), stop.token()),
            None,
        );
        *self.script.lock().unwrap() = None;
        landed
    }

    /// The head, the claimed codes, the index, and the memo with how often
    /// it was ever worked out.
    fn state(&self) -> (worth_query_host::CommitId, Vec<u64>, usize, u64, u64) {
        let pin = self.session.pin().unwrap();
        let lots = pin.query(Lots).unwrap();
        let codes: Vec<u64> = (lots.rows().iter())
            .map(|row| pin.view(row.id().unwrap()).unwrap().code)
            .collect();
        let on_route = worth_query_host::SetProbe::Exact(ROUTE);
        let indexed = pin.probe::<ByRoute>(on_route).unwrap().len();
        let total = pin.once::<Manifest>(Shipment::Every).unwrap();
        let worked = self.totals.load(Ordering::SeqCst);
        (pin.commit(), codes, indexed, total, worked)
    }
}

#[test]
fn a_caught_stop_still_stops() {
    for workers in [1, 2, 8] {
        let world = world(workers);
        world.load(1, None).unwrap();
        let stops = [
            (Caught::Charge, ExecutionStop::BudgetExceeded),
            (Caught::Nested, ExecutionStop::BudgetExceeded),
            (Caught::Mapped, ExecutionStop::BudgetExceeded),
            (Caught::Read, ExecutionStop::Cancelled),
            (Caught::Unasked, ExecutionStop::Cancelled),
            (Caught::ChargeThenRead, ExecutionStop::BudgetExceeded),
        ];
        for (code, (caught, stop)) in (2..).zip(stops) {
            let before = world.state();
            let refused = world.load(code, Some(caught)).unwrap_err();
            // The settlement looks for a cancellation between producers, so
            // beside helpers it may meet this one before the overcharge.
            let raced = workers > 1
                && matches!(caught, Caught::ChargeThenRead)
                && refused.interruption() == Some(worth_query_host::Interruption::Cancelled);
            let expected = match stop {
                ExecutionStop::Cancelled => worth_query_host::Interruption::Cancelled,
                ExecutionStop::TimedOut => worth_query_host::Interruption::TimedOut,
                ExecutionStop::BudgetExceeded => worth_query_host::Interruption::BudgetExceeded,
                ExecutionStop::NestedBudgetExceeded => {
                    worth_query_host::Interruption::NestedBudgetExceeded
                }
                ExecutionStop::WorkerPanicked => worth_query_host::Interruption::WorkerPanicked,
            };
            assert!(
                raced || refused.interruption() == Some(expected),
                "{caught:?} under {workers}: {refused:?}"
            );
            assert_eq!(world.state(), before, "{caught:?} under {workers}");
            // The refused write claimed nothing: the same code is free.
            let lot = world.load(code, None).unwrap();
            let pin = world.session.pin().unwrap();
            assert_eq!(pin.output::<Weigh>(lot).unwrap(), Some(15));
        }
    }
}

#[test]
fn a_scopes_own_stop_is_the_producers_to_handle_and_a_defect_to_pass_on() {
    let world = world(2);
    world.load(1, Some(Caught::Scope)).unwrap();
    let before = world.state();
    let refused = world.load(2, Some(Caught::EscapedScope)).unwrap_err();
    assert_eq!(refused.interruption(), None, "{refused:?}");
    assert!(
        matches!(
            worth_query_runtime::error_inner(&refused),
            worth_query_runtime::ErrorInner::ProducerDefect {
                defect: ProducerDefect::LocalStopEscaped,
                ..
            }
        ),
        "{refused:?}"
    );
    assert_eq!(world.state(), before);
    world.load(2, None).unwrap();
}

#[test]
fn a_settlement_helper_can_share_its_producers_work() {
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::sync::{Barrier, Condvar};
    use std::thread;
    use std::time::Duration;

    let caller = thread::current().id();
    let pair = Barrier::new(2);
    let claimed = AtomicBool::new(false);
    let running = AtomicUsize::new(0);
    let peak = Arc::new(AtomicUsize::new(0));
    let high = peak.clone();
    let ids = Arc::new(Mutex::new(Vec::new()));
    let seen = ids.clone();
    let joined = Condvar::new();
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    let (home, _) = worth_query_open::HomeBuilder::<Freight>::new(
        RamMedia::new(&RamDisk::new()),
        config().workers(policy),
    )
    .bind_row_producer::<Weigh>(move |reads, lot, _| {
        let crates = reads.read_field(lot, Lot::CRATES)?;
        // Neither side can consume both ready lots. The wave may
        // also include other nodes, so both lots can be on helpers.
        // Only one helper gets to run the heavy calculation.
        pair.wait();
        if thread::current().id() == caller || claimed.swap(true, Ordering::SeqCst) {
            return Ok(crates * 3);
        }
        Ok(reads.with_work(|_, work| {
            let values = work.map_ordered(&[1, 2], |_, &factor| {
                let mut threads = seen.lock().unwrap();
                threads.push(thread::current().id());
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                high.fetch_max(now, Ordering::SeqCst);
                joined.notify_all();
                // Only an escape for a serial implementation. The oracle
                // below checks overlap and thread identity, never latency.
                let _joined = joined
                    .wait_timeout_while(threads, Duration::from_secs(10), |ids| ids.len() < 2)
                    .unwrap();
                running.fetch_sub(1, Ordering::SeqCst);
                Ok::<_, worth_exec::Error>(crates * factor)
            })?;
            assert_eq!(values, [crates, crates * 2]);
            Ok(values.into_iter().sum())
        })?)
    })
    .bind_recipe::<Manifest>(|_, _| panic!("settlement never asks for a manifest"))
    .open()
    .unwrap();
    let session = home.session(principal(&home, "keeper", EDITOR)).unwrap();
    let lots = session.act(LoadPair {}).unwrap();
    let pin = session.pin().unwrap();
    for (lot, weight) in lots.into_iter().zip([3, 6]) {
        assert_eq!(pin.output::<Weigh>(lot).unwrap(), Some(weight));
    }
    let threads = ids.lock().unwrap();
    assert_eq!(peak.load(Ordering::SeqCst), 2, "{threads:?}");
    assert_eq!(threads.len(), 2);
    assert!(!threads.contains(&caller));
    assert_ne!(threads[0], threads[1]);
}

#[derive(Default)]
struct Capture {
    pin: std::sync::OnceLock<std::sync::Weak<worth_query_host::ReadHead<Freight>>>,
    helper_refusals: Mutex<Vec<bool>>,
}

impl Capture {
    fn assert_helpers_confined(&self) {
        let mut refusals = self.helper_refusals.lock().unwrap();
        assert!(
            !refusals.is_empty(),
            "no helper attempted the captured read"
        );
        assert!(refusals.iter().all(|&refused| refused), "{refusals:?}");
        refusals.clear();
    }
}

fn capturing_session() -> (Session<Freight>, Arc<Capture>) {
    use std::sync::Weak;
    use std::thread;
    let capture = Arc::new(Capture::default());
    let outer = capture.clone();
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    let home = worth_query_open::HomeBuilder::<Freight>::new(
        RamMedia::new(&RamDisk::new()),
        config().workers(policy),
    )
    .bind_row_producer::<Weigh>(move |reads, lot, rows| {
        let crates = reads.read_field(lot, Lot::CRATES)?;
        if let Some(pin) = outer.pin.get().and_then(Weak::upgrade) {
            let parent = thread::current().id();
            reads.with_work(|_, work| {
                // A pooled caller can otherwise claim all four items before a
                // helper starts. Bound the wait so a serial regression fails.
                let arrived = Mutex::new(false);
                let ready = std::sync::Condvar::new();
                let helpers = work.map_ordered(&[1, 2, 3, 4], |_, &item| {
                    let helper = thread::current().id() != parent;
                    if helper {
                        let refused = matches!(pin.query(Lots), Err(err) if err.code() == "HOST_UNCONFINED_READ");
                        outer.helper_refusals.lock().unwrap().push(refused);
                        *arrived.lock().unwrap() = true;
                        ready.notify_one();
                    } else if item == 1 {
                        let _joined = ready
                            .wait_timeout_while(
                                arrived.lock().unwrap(),
                                std::time::Duration::from_secs(10),
                                |started| !*started,
                            )
                            .unwrap();
                    }
                    Ok::<_, worth_exec::Error>(helper)
                })?;
                assert!(helpers.contains(&true));
                Ok(())
            })?;
        }
        rows.put(Ordinal(0), NewWeight { mass: crates })?;
        Ok(crates)
    })
    .bind_recipe::<Manifest>(|_, _| panic!("unexpected question"))
    .open()
    .unwrap()
    .0;
    let session = home.session(principal(&home, "keeper", EDITOR)).unwrap();
    (session, capture)
}

#[test]
fn a_captured_pin_on_a_nested_settlement_helper_refuses_the_write() {
    let (session, capture) = capturing_session();
    let pin = Arc::new(session.pin().unwrap());
    assert!(capture.pin.set(Arc::downgrade(&pin)).is_ok());
    let load = || session.act(LoadLot { code: 1, crates: 2 });
    let error = load().unwrap_err();
    capture.assert_helpers_confined();
    assert!(
        matches!(
            worth_query_runtime::error_inner(&error),
            worth_query_runtime::ErrorInner::ProducerDefect {
                defect: ProducerDefect::Undeclared,
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(session.pin().unwrap().commit(), pin.commit());
    drop(pin);
    load().unwrap();
}

#[test]
fn historical_settlement_confines_helpers_and_never_caches_a_failed_graph() {
    use worth_query_ops::{CausalBudget, ReadHeadOpsExt};

    let (session, capture) = capturing_session();
    let lot = session.act(LoadLot { code: 1, crates: 2 }).unwrap();
    let past = session.pin().unwrap().commit();
    session.act(LoadLot { code: 2, crates: 3 }).unwrap();
    let current = Arc::new(session.pin().unwrap());
    let head = current.commit();
    assert_ne!(head, past);
    let history = session
        .pin_at(worth_query_host::PinTarget::Commit(past))
        .unwrap();
    let impact = || {
        history.impact(
            lot,
            Lot::CRATES,
            CausalBudget {
                max_depth: 4,
                max_nodes: 8,
            },
        )
    };

    current.query(Lots).unwrap();
    assert!(capture.pin.set(Arc::downgrade(&current)).is_ok());
    // Only the private reconstruction can now run Weigh. A caught refusal
    // leaves an incomplete graph, so the same selection must try again.
    for _ in 0..2 {
        impact().unwrap();
        capture.assert_helpers_confined();
    }
    drop(current);
    assert!(impact()
        .unwrap()
        .derived
        .iter()
        .any(|(_, field)| *field == Weight::MASS.id()));
    assert_eq!(session.pin().unwrap().commit(), head);
}
