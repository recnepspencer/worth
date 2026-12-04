//! Compare each replay against the healthy paid prefix and its typed stop.
use super::*;

pub(super) fn validate_paid_commit(before: &OwnerState, after: &OwnerState, paid: &ObserveAnswer) {
    assert_eq!(
        (paid.terminal, paid.cause.as_ref(), paid.committed),
        (Terminal::Committed, None, 1)
    );
    assert_ne!(after.native_head, before.native_head);
    assert_eq!(
        after.world_installed_commits,
        before.world_installed_commits + 1
    );
    assert_eq!(after.world_recovery_installed, 0);
    assert_eq!(after.provider_commits, before.provider_commits + 1);
}

pub(super) fn unique_positive_prefixes(charges: &[(usize, u64)]) -> Vec<(usize, u64)> {
    let mut seen = std::collections::BTreeSet::new();
    charges
        .iter()
        .enumerate()
        .filter_map(|(pos, &(_, n))| (n > 0 && seen.insert(n)).then_some((pos, n)))
        .collect()
}

pub(super) fn assert_expected_stop_terminal(
    required: u64,
    terminal: Terminal,
    cause: Option<Cause>,
) {
    use graph::{
        WorthQueryApplicationAttemptDenialKind as AttemptDenial,
        WorthQueryApplicationCommitDenialKind as CommitDenial,
        WorthQueryApplicationCommitDenialStage as Stage,
        WorthQueryConditionalReentryFailure as ReentryFailure,
        WorthQueryProviderSessionDenialKind as SessionDenial,
    };
    use worth_query_host::facade::application_contribution::WorthQueryManagedComputationResourceDenial::WorkExhausted;
    let expected = match cause.expect("a denied charge has its cause") {
        // Native packet identities now span the suspended proposed-state pass.
        // The terminal depends on its typed stage/cause, not a fitted ordinal bound.
        Cause::ApplicationExecutionDenied {
            stage: Stage::InvariantExecution,
            cause:
                Ok(SessionDenial::ExecutionResource {
                    denial: WorkExhausted,
                    policy_ancestor: None,
                    ..
                }),
        }
        | Cause::BridgeConditional(
            worth_runtime_bridge::facade::BridgeConditionalDenialKind::ExecutionDenied(
                worth_runtime_bridge::facade::BridgeExecutionDenial::WorkCeiling,
            ),
        )
        | Cause::ApplicationExecutionDenied {
            // The domain write seal charges each realized effect.
            stage: Stage::Idempotency | Stage::DecisionReadSet | Stage::EffectLowering,
            cause:
                Ok(SessionDenial::ExecutionResource {
                    denial: WorkExhausted,
                    partition_identity: None | Some(0) | Some(1),
                    policy_ancestor: None,
                }),
        } => Terminal::Failed,
        Cause::ApplicationCommitDenied(
            CommitDenial::ExecutionResource {
                denial: WorkExhausted,
                partition_identity: None | Some(0) | Some(1),
                policy_ancestor: None,
            }
            | CommitDenial::ExecutionNestedPatternStopped {
                partition_identity: None | Some(0) | Some(1),
            },
        )
        | Cause::Reentry(ReentryFailure::ApplicationAttempt(AttemptDenial::ExecutionRequest(
            SessionDenial::ExecutionResource {
                denial: WorkExhausted,
                partition_identity: None | Some(0) | Some(1),
                policy_ancestor: None,
            },
        ))) => Terminal::Retryable,
        other => panic!("unexpected work-stop cause at a real charge {required}: {other:?}"),
    };
    assert_eq!(terminal, expected, "charge {required}");
}

pub(super) fn verify_prefix_replay(
    label: &str,
    world: &CourtroomWorld,
    initial: &OwnerState,
    baseline_charges: &[(usize, u64)],
    baseline_pos: usize,
    required: u64,
    replay: ObserveAnswer,
) {
    assert_eq!(replay.committed, 0, "{label}: charge {required} committed");
    assert_eq!(
        observe_owner_state(world),
        *initial,
        "{label}: charge {required} mutated owner state"
    );
    assert!(
        replay.charged_work < required,
        "{label}: charge {required} billed {} >= {required}",
        replay.charged_work
    );
    let stop_pos = replay
        .charges
        .iter()
        .position(|&(_, n)| n > required - 1)
        .unwrap_or_else(|| {
            panic!(
                "{label}: charge {required} never crossed {} (len={})",
                required - 1,
                replay.charges.len()
            )
        });
    let prefix_matches = stop_pos == baseline_pos
        && replay.charges[stop_pos].1 == required
        && replay.charges[..=stop_pos]
            .iter()
            .zip(&baseline_charges[..=baseline_pos])
            .all(|(a, b)| a.1 == b.1);
    if !prefix_matches {
        let first_diff = replay
            .charges
            .iter()
            .zip(baseline_charges.iter())
            .enumerate()
            .find(|(_, (a, b))| a.1 != b.1);
        panic!("{label}: charge {required} stopped at {} (pos {stop_pos}), expected {required} (pos {baseline_pos}); first_diff={first_diff:?}", replay.charges[stop_pos].1);
    }
    assert_expected_stop_terminal(required, replay.terminal, replay.cause);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn verify_continuation_replay(
    label: &str,
    world: &CourtroomWorld,
    initial: &OwnerState,
    cold_charges: &[(usize, u64)],
    admission_pos: usize,
    bridge_work: u64,
    baseline_pos: usize,
    required: u64,
    replay: ObserveAnswer,
) {
    assert_eq!(replay.committed, 0, "{label}: charge {required} committed");
    assert_eq!(
        observe_owner_state(world),
        *initial,
        "{label}: charge {required} mutated owner state"
    );
    assert!(
        replay.charged_work >= bridge_work && replay.charged_work < required,
        "{label}: charge {required} billed {} outside [{bridge_work}, {required})",
        replay.charged_work
    );
    assert_eq!(
        replay.charges.first().map(|c| c.1),
        Some(bridge_work),
        "{label}: charge {required} lost bridge_work"
    );
    let tail = &replay.charges[1..];
    let stop_off = tail
        .iter()
        .position(|&(_, n)| n > required - 1)
        .unwrap_or_else(|| {
            panic!(
                "{label}: charge {required} never crossed {} (tail len={})",
                required - 1,
                tail.len()
            )
        });
    let expected_off = baseline_pos - admission_pos;
    let cold_slice = &cold_charges[admission_pos..=baseline_pos];
    let prefix_matches = stop_off == expected_off
        && tail[stop_off].1 == required
        && tail[..=stop_off]
            .iter()
            .zip(cold_slice)
            .all(|(a, b)| a.1 == b.1);
    if !prefix_matches {
        let first_diff = tail
            .iter()
            .zip(cold_slice.iter())
            .enumerate()
            .find(|(_, (a, b))| a.1 != b.1);
        panic!("{label}: charge {required} stopped at {} (pos {}), expected {required} (pos {baseline_pos}); first_diff={first_diff:?}", tail[stop_off].1, admission_pos + stop_off);
    }
    assert_expected_stop_terminal(required, replay.terminal, replay.cause);
}
