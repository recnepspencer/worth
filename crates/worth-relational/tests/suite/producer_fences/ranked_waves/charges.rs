//! What a producer charges is spent by the settlement that keeps its answer,
//! whether it ran there or ahead of its turn.
use super::*;
use worth_exec::{
    unbounded_budget, CancellationSource, ChargedBytes, ExecutionBudget, ExecutionStop, WorkLedger,
};
use worth_relational::Stop;

const UNITS: u64 = 1 << 20;

/// A draft of `count` independent members, whose outputs `producer` makes.
fn drafted(producer: DerivedDecl, count: u64) -> (Tx, Vec<EntityId>) {
    let schema =
        indexed_items(ranked().table(ITEM)).derived(producer.ranked(RANK, OWNER).reads_indexes());
    let db = Race::new(schema.build().unwrap());
    let mut tx = db.begin(&db.genesis, 1);
    let team = tx
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    let ids = (1..=count).map(|rank| insert(&mut tx, team, rank, rank as i64 * 10));
    let ids = ids.collect();
    (tx, ids)
}

/// Settles four independent members, each charging [`UNITS`], under
/// `ceiling`, and says how often each ran and how many ran at once.
fn settled(
    policy: ExecutionRequestPolicy,
    ceiling: u64,
) -> (Result<(), Error>, WorkLedger, Vec<usize>, usize) {
    let overlap = Arc::new(Overlap::default());
    let concurrent = policy != ExecutionRequestPolicy::Serial;
    overlap.0.lock().unwrap().wait_for = if concurrent { 4 } else { 0 };
    let producer = {
        let overlap = overlap.clone();
        DerivedDecl::tracked(WINNER, move |reads, id| {
            let rank = reads.rank()?.unwrap();
            overlap.enter(rank);
            reads.with_work(|_, work| Ok(work.charge(UNITS / 4, ChargedBytes::ZERO)?))?;
            reads.with_work(|_, work| Ok(work.charge(3 * UNITS / 4, ChargedBytes::ZERO)?))?;
            Ok(DerivedOutput::Inline(
                reads.get(id, RANK)?.unwrap().to_vec(),
            ))
        })
    };
    let (mut tx, _) = drafted(producer, 4);
    let budget = ExecutionBudget::bounded(ceiling.try_into().unwrap(), std::num::NonZeroU64::MAX);
    let work = issue_root_work(policy, budget, uncancellable_token());
    let outcome = worth_relational::settle_unsealed(&mut tx, &work);
    let counts = overlap.0.lock().unwrap();
    (outcome, work.ledger(), counts.calls.to_vec(), counts.peak)
}

#[test]
fn answers_worked_out_ahead_cost_what_they_cost_in_turn() {
    let (serial, spent, calls, peak) = settled(ExecutionRequestPolicy::Serial, 8 * UNITS);
    serial.unwrap();
    assert_eq!((calls, peak), (vec![1; 4], 1));
    assert!(spent.work_units() >= 4 * UNITS);
    let (ahead, charged, calls, peak) = settled(parallel(), 8 * UNITS);
    ahead.unwrap();
    assert_eq!((calls, peak), (vec![1; 4], 4));
    let total = |ledger: WorkLedger| (ledger.work_units(), ledger.charged_bytes());
    assert_eq!(total(charged), total(spent));
}

#[test]
fn answers_worked_out_ahead_stop_a_settlement_they_overrun() {
    for policy in [ExecutionRequestPolicy::Serial, parallel()] {
        let (refused, ..) = settled(policy, 3 * UNITS);
        assert_eq!(
            refused.unwrap_err().interruption(),
            Some(Stop::Execution(ExecutionStop::BudgetExceeded)),
            "{policy:?}"
        );
    }
}

/// Two outputs settled for a preview, left alone and then cancelled at the
/// second, whose producer hides the refusal. The Lean model proves how each
/// settlement ends and how many outputs its rehearsal then holds.
#[test]
fn a_cancelled_preview_settlement_replays_the_proved_vector() {
    let lean = include_str!(
        "../../../../../../proofs/lean/composition/stopped_attempt/StoppedAttempt.lean"
    );
    let mut observed = Vec::new();
    for cancels in [false, true] {
        let source = CancellationSource::new();
        let canceller = source.clone();
        let producer = DerivedDecl::tracked(WINNER, move |reads, id| {
            if cancels && reads.rank()? == Some(2) {
                canceller.cancel();
            }
            let _hidden = reads.with_work(|_, work| Ok(work.charge(1, ChargedBytes::ZERO)?));
            Ok(DerivedOutput::Inline(
                reads.get(id, RANK)?.unwrap().to_vec(),
            ))
        });
        let (mut tx, ids) = drafted(producer, 2);
        let policy = ExecutionRequestPolicy::Serial;
        let work = issue_root_work(policy, unbounded_budget(), source.token());
        let ended = worth_relational::settle_unsealed(&mut tx, &work);
        observed.push(match ended.map_err(|refused| refused.interruption()) {
            Ok(()) => 0,
            Err(None) => 1,
            Err(Some(_)) => 2,
        });
        let kept = |id: &&EntityId| tx.get(**id, WINNER).unwrap().is_some();
        let kept = ids.iter().filter(kept).count();
        // A draft whose settlement failed offers nothing to a later one.
        observed.push(tx.rehearsal().map_or(0, |_| kept));
    }
    let start = lean
        .split("def previewVector : List Nat := [")
        .nth(1)
        .unwrap();
    let proved = start.split(']').next().unwrap().split(", ");
    assert_eq!(
        observed,
        proved.map(|n| n.parse().unwrap()).collect::<Vec<usize>>()
    );
}

#[test]
fn failing_replay_spends_the_accepted_prefix() {
    let run = |policy| {
        let (result, ledger, ..) = settled(policy, 2 * UNITS + UNITS / 2);
        assert_eq!(
            result.unwrap_err().interruption(),
            Some(Stop::Execution(ExecutionStop::BudgetExceeded))
        );
        (ledger.work_units(), ledger.charged_bytes())
    };
    let serial = run(ExecutionRequestPolicy::Serial);
    assert!(serial.0 >= 2 * UNITS + UNITS / 4);
    assert_eq!(run(parallel()), serial);
}

#[test]
fn cancelled_settlement_without_callbacks_refuses() {
    for (schema, unrelated) in [(members(), false), (ranked().table(ITEM), true)] {
        let db = Race::new(schema.build().unwrap());
        let mut tx = db.begin(&db.genesis, 1);
        if unrelated {
            tx.create(ITEM, 0, ScopeKey::DEFAULT).unwrap();
        }
        let cancel = CancellationSource::new();
        cancel.cancel();
        let work = issue_root_work(
            ExecutionRequestPolicy::Serial,
            unbounded_budget(),
            cancel.token(),
        );
        assert_eq!(
            worth_relational::settle_unsealed(&mut tx, &work)
                .unwrap_err()
                .interruption(),
            Some(Stop::Execution(ExecutionStop::Cancelled))
        );
    }
}

#[test]
fn a_bounded_stage_names_its_index_and_stop() {
    let db = Race::new(members().build().unwrap());
    let mut tx = db.begin(&db.genesis, 1);
    let budget = ExecutionBudget::bounded(1.try_into().unwrap(), std::num::NonZeroU64::MAX);
    let work = issue_root_work(
        ExecutionRequestPolicy::Serial,
        budget,
        uncancellable_token(),
    );
    let error = tx
        .stage(&work, |_| {
            work.charge(2, worth_exec::ChargedBytes::ZERO)?;
            Ok(())
        })
        .unwrap_err();
    assert!(matches!(error, Error::Stage { stage: 0, .. }));
    assert_eq!(
        error.interruption(),
        Some(Stop::Execution(ExecutionStop::BudgetExceeded))
    );
}
