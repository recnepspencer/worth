use super::{
    Failure, ReclaimSchedule, Slice, SliceOutcome, EVACUATION_MOVES, PASSES, PASS_ARTIFACTS,
    PASS_BYTES, REPACK_GENERATIONS, ROUNDS, SLICE_ARTIFACTS, SLICE_GENERATIONS, SLICE_MOVES,
};
use worth_store::physical_runtime::{
    PhysicalArenaEvacuationPass, PhysicalArenaEvacuationPassEnd as EvacuationEnd,
    PhysicalReclaimBudget, PhysicalReclaimPass, PhysicalReclaimPassEnd as ReclaimEnd,
    PhysicalRetirementDenial as Denial, PhysicalSealedPageRepackPass,
    PhysicalSealedPageRepackPassEnd as RepackEnd,
};

fn repacked(repacked_generations: u64, end: RepackEnd) -> SliceOutcome {
    SliceOutcome::Repacked(PhysicalSealedPageRepackPass {
        repacked_generations,
        end,
    })
}

fn evacuated(moved_extents: u64, end: EvacuationEnd) -> SliceOutcome {
    SliceOutcome::Evacuated(PhysicalArenaEvacuationPass { moved_extents, end })
}

fn reclaimed(retired_artifacts: u64, retired_bytes: u64, end: ReclaimEnd) -> SliceOutcome {
    reclaimed_with_discovery(retired_artifacts, 0, retired_bytes, end)
}

fn reclaimed_with_discovery(
    retired_artifacts: u64,
    discovered_superseded: u64,
    retired_bytes: u64,
    end: ReclaimEnd,
) -> SliceOutcome {
    SliceOutcome::Reclaimed(PhysicalReclaimPass {
        retired_artifacts,
        retired_bytes,
        discovered_superseded,
        end,
    })
}

fn reclaim(artifacts: u64, bytes: u64) -> Slice {
    Slice::Reclaim(PhysicalReclaimBudget::new(artifacts, bytes))
}

/// The slices a schedule names while answered by `outcomes` in order, and
/// how it ended; the Lean model's `scripted`.
fn scripted(outcomes: &[SliceOutcome]) -> (Vec<Slice>, Result<(), Failure>) {
    let mut schedule = ReclaimSchedule::new();
    let mut held = Vec::new();
    for outcome in outcomes {
        let Some(slice) = schedule.next_slice() else {
            break;
        };
        held.push(slice);
        if let Err(failure) = schedule.record(*outcome) {
            return (held, Err(failure));
        }
    }
    (held, Ok(()))
}

/// A Store answering every slice by spending exactly what it was given.
fn full_answer(slice: Slice) -> SliceOutcome {
    match slice {
        Slice::Repack { generations } => repacked(generations, RepackEnd::BudgetExhausted),
        Slice::RepackCheckpoint => SliceOutcome::RepackCheckpointed,
        Slice::Evacuate { moves } => evacuated(moves, EvacuationEnd::BudgetExhausted),
        Slice::Reclaim(budget) => reclaimed(
            budget.max_artifacts(),
            budget.max_bytes() / 8,
            ReclaimEnd::BudgetExhausted,
        ),
    }
}

#[test]
fn full_slices_spend_exactly_the_monolithic_ceiling_one_short_hold_at_a_time() {
    let mut schedule = ReclaimSchedule::new();
    let (mut holds, mut generations, mut repack_checkpoints, mut moves, mut artifacts) =
        (0, 0, 0, 0, 0);
    while let Some(slice) = schedule.next_slice() {
        holds += 1;
        match slice {
            Slice::Repack { generations: g } => {
                assert!((1..=SLICE_GENERATIONS).contains(&g));
                generations += g;
            }
            Slice::RepackCheckpoint => {
                repack_checkpoints += 1;
            }
            Slice::Evacuate { moves: m } => {
                assert!((1..=SLICE_MOVES).contains(&m));
                moves += m;
            }
            Slice::Reclaim(budget) => {
                assert!((1..=SLICE_ARTIFACTS).contains(&budget.max_artifacts()));
                assert!(budget.max_bytes() <= PASS_BYTES);
                artifacts += budget.max_artifacts();
            }
        }
        schedule.record(full_answer(slice)).unwrap();
    }
    let rounds = ROUNDS as u64;
    assert_eq!(generations, rounds * REPACK_GENERATIONS);
    assert_eq!(repack_checkpoints, rounds);
    assert_eq!(moves, rounds * EVACUATION_MOVES);
    assert_eq!(artifacts, rounds * PASSES as u64 * PASS_ARTIFACTS);
    assert_eq!(
        holds, 226,
        "2 rounds of 16 repack, 1 trailing repack checkpoint, 64 move and 32 reclaim holds"
    );
}

#[test]
fn schedule_reproduces_the_lean_model_vectors() {
    // `vector_idle`
    let (held, result) = scripted(&[
        repacked(0, RepackEnd::Idle),
        evacuated(0, EvacuationEnd::Idle),
        reclaimed(0, 0, ReclaimEnd::Drained),
    ]);
    let full_window = PASS_BYTES;
    assert_eq!(
        held,
        [
            Slice::Repack { generations: 1 },
            Slice::Evacuate { moves: 1 },
            reclaim(8, full_window),
        ]
    );
    assert!(result.is_ok());

    // `vector_progressing_round`
    let (held, result) = scripted(&[
        repacked(1, RepackEnd::BudgetExhausted),
        repacked(1, RepackEnd::BudgetExhausted),
        repacked(0, RepackEnd::BudgetExhausted),
        SliceOutcome::RepackCheckpointed,
        evacuated(0, EvacuationEnd::AwaitingRetirement),
        reclaimed(8, 1_048_576, ReclaimEnd::BudgetExhausted),
        reclaimed(3, 0, ReclaimEnd::Drained),
        repacked(0, RepackEnd::Idle),
        evacuated(0, EvacuationEnd::Idle),
        reclaimed(0, 0, ReclaimEnd::Drained),
    ]);
    assert_eq!(
        held,
        [
            Slice::Repack { generations: 1 },
            Slice::Repack { generations: 1 },
            Slice::Repack { generations: 1 },
            Slice::RepackCheckpoint,
            Slice::Evacuate { moves: 1 },
            reclaim(8, full_window),
            reclaim(8, 66_060_288),
            Slice::Repack { generations: 1 },
            Slice::Evacuate { moves: 1 },
            reclaim(8, full_window),
        ]
    );
    assert!(result.is_ok());

    // `vector_fatal_after_new_pass`
    let (held, result) = scripted(&[
        repacked(0, RepackEnd::Idle),
        evacuated(0, EvacuationEnd::Idle),
        reclaimed(2, 67_000_000, ReclaimEnd::BudgetExhausted),
        reclaimed(0, 0, ReclaimEnd::Denied(Denial::Delete)),
    ]);
    assert_eq!(
        held,
        [
            Slice::Repack { generations: 1 },
            Slice::Evacuate { moves: 1 },
            reclaim(8, full_window),
            reclaim(8, full_window),
        ]
    );
    assert!(matches!(result, Err(Failure::Retirement(Denial::Delete))));

    // `vector_stopped_mid_round`
    let (held, result) = scripted(&[
        repacked(1, RepackEnd::BudgetExhausted),
        repacked(0, RepackEnd::Refused),
        SliceOutcome::RepackCheckpointed,
        evacuated(1, EvacuationEnd::BudgetExhausted),
        SliceOutcome::Stopped,
        reclaimed(0, 0, ReclaimEnd::Drained),
    ]);
    assert_eq!(
        held,
        [
            Slice::Repack { generations: 1 },
            Slice::Repack { generations: 1 },
            Slice::RepackCheckpoint,
            Slice::Evacuate { moves: 1 },
            Slice::Evacuate { moves: 1 },
        ]
    );
    assert!(result.is_ok());
}

#[test]
fn a_stop_in_any_phase_names_no_further_slice() {
    let prefixes: [&[SliceOutcome]; 4] = [
        &[],
        &[repacked(1, RepackEnd::Refused)],
        &[repacked(0, RepackEnd::Idle)],
        &[
            repacked(0, RepackEnd::Idle),
            evacuated(0, EvacuationEnd::Idle),
        ],
    ];
    for prefix in prefixes {
        let mut schedule = ReclaimSchedule::new();
        for outcome in prefix {
            schedule.record(*outcome).unwrap();
        }
        assert!(schedule.next_slice().is_some());
        schedule.record(SliceOutcome::Stopped).unwrap();
        assert_eq!(schedule.next_slice(), None);
    }
}

#[test]
fn only_denials_a_later_checkpoint_clears_are_deferred() {
    let deferred = [
        Denial::Absent,
        Denial::Protected,
        Denial::Waiting,
        Denial::ArenaIndexCapacity,
    ];
    let fatal = [
        Denial::Unresolved,
        Denial::Retained,
        Denial::WalWrite,
        Denial::Delete,
        Denial::Checkpoint,
    ];
    for denial in deferred.into_iter().chain(fatal) {
        let (held, result) = scripted(&[
            repacked(1, RepackEnd::Refused),
            SliceOutcome::RepackCheckpointed,
            evacuated(0, EvacuationEnd::Idle),
            reclaimed(0, 0, ReclaimEnd::Denied(denial)),
            repacked(0, RepackEnd::Idle),
        ]);
        if deferred.contains(&denial) {
            // The round repacked, so the next round's first slice follows.
            assert!(result.is_ok(), "{denial:?}");
            assert_eq!(held.len(), 5, "{denial:?}");
        } else {
            assert!(
                matches!(result, Err(Failure::Retirement(failed)) if failed == denial),
                "{denial:?}"
            );
            assert_eq!(held.len(), 4, "{denial:?}");
        }
    }
}

#[test]
fn discovery_saturated_reclaim_slices_spend_full_monolithic_pass_quota() {
    let mut schedule = ReclaimSchedule::new();
    schedule.record(repacked(0, RepackEnd::Idle)).unwrap();
    schedule.record(evacuated(0, EvacuationEnd::Idle)).unwrap();
    let mut slices = 0u64;
    let mut discovered_total = 0u64;
    while let Some(slice) = schedule.next_slice() {
        let Slice::Reclaim(budget) = slice else {
            panic!("expected reclaim slice, got {slice:?}");
        };
        slices += 1;
        discovered_total += budget.max_artifacts();
        schedule
            .record(reclaimed_with_discovery(
                0,
                budget.max_artifacts(),
                0,
                ReclaimEnd::BudgetExhausted,
            ))
            .unwrap();
    }
    assert_eq!(discovered_total, PASSES as u64 * PASS_ARTIFACTS);
    assert_eq!(slices, PASSES as u64 * (PASS_ARTIFACTS / SLICE_ARTIFACTS));
}

#[test]
fn out_of_contract_counts_saturate_without_overflow_panic() {
    let mut schedule = ReclaimSchedule::new();
    schedule
        .record(repacked(u64::MAX, RepackEnd::BudgetExhausted))
        .unwrap();
    schedule.record(SliceOutcome::RepackCheckpointed).unwrap();
    schedule
        .record(evacuated(u64::MAX, EvacuationEnd::BudgetExhausted))
        .unwrap();
    schedule
        .record(reclaimed_with_discovery(
            u64::MAX,
            u64::MAX,
            u64::MAX,
            ReclaimEnd::BudgetExhausted,
        ))
        .unwrap();
    assert!(schedule.next_slice().is_some());
}
