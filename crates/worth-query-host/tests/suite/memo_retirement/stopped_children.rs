//! A parent that handles its child's refusal still cannot answer once the
//! request itself stopped: every enclosing demand refuses with the stop,
//! typed or not, and none of them is kept. A nested scope's stop is its own.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Barrier;
use worth_query_host::Stop;

use worth_query_decl::Answer;
use worth_query_host::{
    CancellationSource, ChargedBytes, ExecutionBudget, ExecutionStop, JobContext, Work,
};

use super::*;
use crate::suite::fixture::{budget, TurnedDown};
use crate::suite::lean_vectors::{definition, numbers};

const CHILD: i64 = 3;

/// What the innermost child meets on its way to its answer.
#[derive(Clone, Copy, WorthBinaryValue)]
#[worth(namespace = "desk.meets")]
#[repr(u8)]
pub enum Meets {
    /// A charge of six.
    Charge = 1,
    /// The same once the request was cancelled.
    Cancel = 2,
    /// The same in a scope of its own.
    NestedScope = 3,
    /// The same, whose refusal it hides.
    HiddenCharge = 4,
    HiddenCancel = 5,
    /// The same from inside a scope that has room for it.
    ChargeOutsideScope = 6,
    CancelOutsideScope = 7,
}

impl WorthQuestion for Meets {}

#[derive(WorthProducer)]
#[worth(producer = "desk.child", evaluation = fresh, question = Meets, output = i64, reads(Plate::SIZE))]
pub struct Child;

/// A demand of the child, asked for by one parent or by its own parent too.
#[derive(Clone, Copy, WorthBinaryValue)]
#[worth(namespace = "desk.around")]
pub struct Around {
    meets: Meets,
    twice: bool,
}

impl WorthQuestion for Around {}

/// Answers 0 where the demand below it refuses.
#[derive(WorthProducer)]
#[worth(producer = "desk.untyped", evaluation = fresh, question = Around, output = i64, uses(Untyped, Child))]
pub struct Untyped;

/// The same by a recipe that declares a refusal.
#[derive(WorthProducer)]
#[worth(producer = "desk.typed", evaluation = fresh, question = Around, output = i64, refusal = TurnedDown, uses(Typed, Child))]
pub struct Typed;

/// Three demands whose runs overlap once.
#[derive(Clone, Copy, WorthBinaryValue)]
#[worth(namespace = "desk.overlap")]
#[repr(u8)]
pub enum Overlap {
    /// Asks for the next two together.
    Both = 1,
    /// Asks twice for the last.
    Twice = 2,
    /// Overruns a scope of its own and answers around it.
    Overruns = 3,
    /// Charges three.
    Charges = 4,
}

impl WorthQuestion for Overlap {}

#[derive(WorthProducer)]
#[worth(producer = "desk.overlapping", evaluation = fresh, question = Overlap, output = i64, uses(Overlapping))]
pub struct Overlapping;

worth_program! {
    pub struct Desk;
    name: "press.desk", entities: [Plate], actions: [Cut],
    producers: [Child, Untyped, Typed, Overlapping],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// What the recipes of one home share with the test that asks them.
struct Hand {
    cancel: CancellationSource,
    /// The units a child's own scope holds.
    scope: AtomicU64,
    runs: AtomicU64,
    overlaps: AtomicBool,
    sync: Barrier,
}

fn child(work: &Work, meets: Meets, hand: &Hand) -> Result<i64, Error> {
    hand.runs.fetch_add(1, Ordering::SeqCst);
    let charge = |work: &Work| Ok::<_, Error>(work.charge(6, ChargedBytes::ZERO)?);
    let cancelled = matches!(
        meets,
        Meets::Cancel | Meets::HiddenCancel | Meets::CancelOutsideScope
    );
    let hidden = || {
        if cancelled {
            hand.cancel.cancel();
        }
        drop(charge(work));
    };
    match meets {
        Meets::Charge => charge(work)?,
        Meets::Cancel => {
            hand.cancel.cancel();
            charge(work)?;
        }
        Meets::NestedScope => {
            let units = hand.scope.load(Ordering::SeqCst);
            work.nested(budget(units, 64), charge)?;
        }
        Meets::HiddenCharge | Meets::HiddenCancel => hidden(),
        Meets::ChargeOutsideScope | Meets::CancelOutsideScope => {
            work.nested(budget(1, 64), |_| {
                hidden();
                Ok::<_, Error>(())
            })?;
        }
    }
    Ok(CHILD)
}

fn around<W>(c: &Confined<'_, Desk, W>, asked: &Around) -> Result<i64, Demanded<W::Refusal>>
where
    Desk: Declares<Producer, W>,
    W: WorthRecipe<Question = Around, Output = i64> + Uses<W> + Uses<Child>,
{
    let (meets, twice) = (asked.meets, false);
    Ok(match asked.twice {
        true => match c.ask::<W>(&Around { meets, twice }) {
            Ok(Answer::Answered(answer)) => answer,
            Ok(Answer::Declined(_)) => panic!("nobody declines"),
            Err(_) => 0,
        },
        false => c.ask::<Child>(&meets).map_or(0, answered),
    })
}

fn overlapping(
    c: &Confined<'_, Desk, Overlapping>,
    asked: Overlap,
    hand: &Hand,
) -> Result<i64, Demanded<NoRefusal>> {
    match asked {
        Overlap::Both => {
            let answers = c.ask_each::<Overlapping>(&[Overlap::Twice, Overlap::Overruns])?;
            Ok(answers.into_iter().map(answered).sum())
        }
        Overlap::Twice => {
            c.ask::<Overlapping>(&Overlap::Charges)?;
            Ok(answered(c.ask::<Overlapping>(&Overlap::Charges)?))
        }
        Overlap::Charges => c.with_work(|_, work| {
            hand.runs.fetch_add(1, Ordering::SeqCst);
            work.charge(3, ChargedBytes::ZERO).map_err(Error::from)?;
            hand.sync.wait();
            hand.sync.wait();
            Ok(CHILD)
        }),
        Overlap::Overruns => c.with_work(|_, work| {
            // Only the speculative run overlaps the other question. Its
            // nested refusal forces a serial replay after that has finished.
            let overlaps = hand.overlaps.swap(false, Ordering::SeqCst);
            if overlaps {
                hand.sync.wait();
            }
            let local: Result<(), Error> = work.nested(budget(1, 64), |scope| {
                Ok(scope.charge(2, ChargedBytes::ZERO)?)
            });
            if overlaps {
                hand.sync.wait();
            }
            let stop = local.unwrap_err().interruption();
            assert_eq!(
                stop,
                Some(Stop::Execution(ExecutionStop::NestedBudgetExceeded))
            );
            Ok(0)
        }),
    }
}

/// Asks what a parent of a parent of the child answers, typed or not.
fn quoted(ctx: &JobContext<'_, Desk>, typed: bool, meets: Meets) -> Result<i64, Error> {
    let asked = Around { meets, twice: true };
    if typed {
        return Ok(match ctx.ask::<Typed>(&asked)? {
            Answer::Answered(answer) => answer,
            Answer::Declined(refusal) => panic!("nobody declined: {refusal}"),
        });
    }
    Ok(answered(ctx.ask::<Untyped>(&asked)?))
}

struct Asker {
    home: Home<Desk>,
    session: Session<Desk>,
    hand: Arc<Hand>,
}

fn asker() -> Asker {
    let hand = Arc::new(Hand {
        cancel: CancellationSource::new(),
        scope: AtomicU64::new(5),
        runs: AtomicU64::new(0),
        overlaps: AtomicBool::new(true),
        sync: Barrier::new(2),
    });
    let (children, overlaps) = (hand.clone(), hand.clone());
    let workers = worth_query_host::ExecutionRequestPolicy::Automatic(2.try_into().unwrap());
    let media = RamMedia::new(&RamDisk::new());
    let home = Home::<Desk>::builder(media, config().workers(workers))
        .recipe::<Child>(move |c, meets| c.with_work(|_, work| Ok(child(work, *meets, &children)?)))
        .recipe::<Untyped>(around)
        .recipe::<Typed>(around)
        .recipe::<Overlapping>(move |c, asked| overlapping(c, *asked, &overlaps));
    let home = home.open().unwrap().0;
    let session = session(&home);
    Asker {
        home,
        session,
        hand,
    }
}

/// A request that holds the child's charge, and one that does not.
const AMPLE: u64 = 1_000;
const TIGHT: u64 = 5;

fn bytes(units: u64) -> ExecutionBudget {
    budget(units, 1 << 20)
}

impl Asker {
    /// A request under `units` ends with `stop`, as its outermost demand
    /// already did, and leaves nothing kept.
    fn stops(&self, units: u64, (typed, meets): (bool, Meets), stop: ExecutionStop) {
        let token = self.hand.cancel.token();
        let job = self.session.compute_job(bytes(units), token).unwrap();
        let mut immediate = None;
        let run = job.run(|ctx| {
            let answer = quoted(ctx, typed, meets);
            immediate = answer.as_ref().err().and_then(Error::interruption);
            // The job stops however it goes on.
            Ok(answer.unwrap_or(0))
        });
        assert_eq!(immediate, Some(Stop::Execution(stop)), "typed: {typed}");
        assert_eq!(run.unwrap_err().interruption(), Some(Stop::Execution(stop)));
        assert_eq!(self.resident(), 0, "typed: {typed}");
    }

    fn resident(&self) -> usize {
        self.home.memo_stats().unwrap().resident
    }

    /// What an unhurried request then answers, and that it had to work it
    /// out.
    fn afterwards(&self, typed: bool, meets: Meets) {
        self.hand.runs.store(0, Ordering::SeqCst);
        self.hand.scope.store(AMPLE, Ordering::SeqCst);
        let token = CancellationSource::new().token();
        let job = self.session.compute_job(bytes(AMPLE), token).unwrap();
        let answer = job.run(|ctx| quoted(ctx, typed, meets)).unwrap().0;
        let runs = self.hand.runs.load(Ordering::SeqCst);
        assert_eq!((answer, runs), (CHILD, 1), "typed: {typed}");
    }
}

#[test]
fn a_childs_budget_stop_ends_every_demand_that_handles_it() {
    for typed in [false, true] {
        let asker = asker();
        let asked = (typed, Meets::Charge);
        asker.stops(TIGHT, asked, ExecutionStop::BudgetExceeded);
        asker.afterwards(typed, Meets::Charge);
    }
}

#[test]
fn a_childs_cancel_ends_every_demand_that_handles_it() {
    for typed in [false, true] {
        let asker = asker();
        asker.stops(AMPLE, (typed, Meets::Cancel), ExecutionStop::Cancelled);
        asker.afterwards(typed, Meets::Cancel);
    }
}

#[test]
fn a_nested_scopes_stop_in_a_child_leaves_an_untyped_parent_its_fallback() {
    let asker = asker();
    let token = asker.hand.cancel.token();
    let job = asker.session.compute_job(bytes(AMPLE), token).unwrap();
    let answer = job.run(|ctx| quoted(ctx, false, Meets::NestedScope));
    assert_eq!(answer.unwrap().0, 0, "the request goes on with a fallback");
    // Another request may ask with a wider scope.
    assert_eq!(asker.resident(), 0);
    asker.afterwards(false, Meets::NestedScope);
}

/// A child that hides its own refused charge has only part of an answer.
/// Another request with the budget for it must work it out again.
#[test]
fn no_demand_around_a_child_that_hides_its_own_stop_is_kept() {
    hidden_stop(Meets::HiddenCharge, Meets::HiddenCancel);
}

#[test]
fn a_nested_callback_cannot_hide_a_stop_on_the_outer_work() {
    hidden_stop(Meets::ChargeOutsideScope, Meets::CancelOutsideScope);
}

fn hidden_stop(overruns: Meets, cancels: Meets) {
    for typed in [false, true] {
        for (meets, stop) in [
            (overruns, ExecutionStop::BudgetExceeded),
            (cancels, ExecutionStop::Cancelled),
        ] {
            let asker = asker();
            asker.stops(TIGHT, (typed, meets), stop);
            asker.afterwards(typed, meets);
        }
    }
}

/// The model of `StoppedAttempt.lean` proves how a job ends (0 an answer, 1 a
/// local refusal, 2 the request's stop) and how many of its three demands
/// are kept, by what the innermost child met.
#[test]
fn a_childs_refusal_replays_the_proved_memo_vector() {
    let lean =
        include_str!("../../../../../proofs/lean/composition/stopped_attempt/StoppedAttempt.lean");
    let mut observed = Vec::new();
    for typed in [false, true] {
        for (meets, units) in [
            (Meets::Charge, AMPLE),
            (Meets::Charge, TIGHT),
            (Meets::Cancel, AMPLE),
            (Meets::NestedScope, AMPLE),
            (Meets::HiddenCharge, TIGHT),
        ] {
            let asker = asker();
            let token = asker.hand.cancel.token();
            let job = asker.session.compute_job(bytes(units), token).unwrap();
            let ended = job.run(|ctx| quoted(ctx, typed, meets));
            observed.push(match ended.map_err(|refused| refused.interruption()) {
                Ok(_) => 0,
                Err(Some(Stop::Execution(ExecutionStop::NestedBudgetExceeded))) => 1,
                Err(Some(_)) => 2,
                Err(None) => panic!("the child refused for no stop"),
            });
            observed.push(asker.resident() as u64);
        }
    }
    assert_eq!(observed, numbers(definition(lean, "memoVector")));
}

#[test]
fn a_siblings_nested_refusal_leaves_the_grandchild_cached() {
    let asker = asker();
    let token = asker.hand.cancel.token();
    let job = asker.session.compute_job(bytes(8), token).unwrap();
    let (answer, spent) = job
        .run(|ctx| ctx.ask::<Overlapping>(&Overlap::Both))
        .unwrap();
    assert_eq!(answered(answer), CHILD);
    assert_eq!(asker.hand.runs.load(Ordering::SeqCst), 1);
    // One for each of the four recipes, and the grandchild's own three.
    assert_eq!(spent.work_units(), 4 + 3);
}

#[test]
fn competing_job_stops_keep_the_first() {
    let lean =
        include_str!("../../../../../proofs/lean/composition/stopped_attempt/StoppedAttempt.lean");
    let mut observed = Vec::new();
    for cancel_first in [false, true] {
        let asker = asker();
        let cancel = &asker.hand.cancel;
        let job = asker
            .session
            .compute_job(bytes(TIGHT), cancel.token())
            .unwrap();
        let result = job.run(|ctx| {
            if cancel_first {
                cancel.cancel();
            }
            drop(ctx.charge(6, 0));
            cancel.cancel();
            drop(ctx.charge(6, 0));
            Ok(())
        });
        observed.push(match result.unwrap_err().interruption() {
            Some(Stop::Execution(ExecutionStop::BudgetExceeded)) => 1,
            Some(Stop::Execution(ExecutionStop::Cancelled)) => 2,
            other => panic!("unexpected stop {other:?}"),
        });
    }
    assert_eq!(observed, numbers(definition(lean, "competingVector")));
}
