//! Kill unified Store recovery and application opening across build identity
//! changes and D14 discard. Verify each reopen in a fresh Session process.
use super::super::super::{opening, session::Session};
use super::super::oracle_verifier::{
    build_reference, prepare_prefix, ReferenceSnapshots, TARGET_KEY, TARGET_VAL,
};
use super::super::recovery_fixtures::{discover_committed_wal_ordinal, MutationCut};
use super::super::recovery_interruption_oracle::{
    kill_recovery_with_build_and_ctx, opening_stage_index,
};
use super::super::{BUILD_PRIMARY, BUILD_SECONDARY, BUILD_TERTIARY};
use super::verify::{
    checkpoint_and_discard, close_expecting_discarded, close_normal, inspect_cadence,
    settle_drift_and_follow,
};
use super::{assert_cadence_checkpointed, assert_cadence_discarded, run_parallel_items, Posture};
use crate::recovery_interruption::leave_staged_orphan;
use std::path::Path;
use worth_execution::ExecutionRequest;
use worth_query_testkit_application_oracle::facade::host_observation::{
    adversarial_verdict::classify_and_verify_reopen,
    comparison::{self, HostOracleComparison},
};
use worth_store::physical_runtime::PhysicalRecoveryYieldpointStage as PhysStage;
use worth_store_application::{
    ApplicationHomeOpeningEdge as OpenEdge, ApplicationHomeOpeningStage as OpenStage,
};

#[test]
fn host_recovery_every_stage_across_build_change_and_d14_discard() {
    run_all_recovery_stages_exhaustive();
}

pub(in super::super) fn run_all_recovery_stages_exhaustive() {
    let req = opening::serial();
    let execution = ExecutionRequest::serial(&req);
    let reference = build_reference(&execution);
    let committed_ordinal = discover_committed_wal_ordinal(&execution);
    let mut d14_stage_specs: Vec<_> = PhysStage::UNIFIED_OPEN
        .into_iter()
        .map(|stage| format!("phys:{}", stage.label()))
        .collect();
    for stage in OpenStage::ALL {
        for edge in [OpenEdge::Before, OpenEdge::After] {
            let edge_tag = if edge == OpenEdge::Before {
                "before"
            } else {
                "after"
            };
            d14_stage_specs.push(format!("open:{}:{edge_tag}", opening_stage_index(stage)));
        }
    }

    run_parallel_items(
        "C4b.3 every recovery stage x D14 x build",
        &d14_stage_specs,
        |spec| {
            let w_req = opening::serial();
            let w_exec = ExecutionRequest::serial(&w_req);
            run_d14_recovery_stage(spec, committed_ordinal, &reference, &w_exec);
        },
    );

    // Chain four recovery kills across all three mutation postures.
    let chain = [
        (
            format!("phys:{}", PhysStage::WalStaged.label()),
            BUILD_SECONDARY,
        ),
        (
            format!("phys:{}", PhysStage::RootPublicationComplete.label()),
            BUILD_TERTIARY,
        ),
        ("open:2:after".to_owned(), BUILD_PRIMARY),
        ("open:4:after".to_owned(), BUILD_SECONDARY),
    ];
    for posture in Posture::ALL {
        let label = format!("recovery-chain-dims/{posture:?}");
        let root = tempfile::tempdir().unwrap();
        let home_dir = root.path().join("home");
        let discard_gen = prepare_discarded_then_kill(
            &home_dir,
            root.path(),
            &posture.mutation_cut(committed_ordinal),
            &execution,
            &label,
        );
        for (spec, build) in &chain {
            kill_recovery_with_build_and_ctx(
                &home_dir,
                spec,
                Some(build),
                &format!("{label}/chain/{spec}/{build}"),
            );
        }
        verify_recovered_d14_session(
            (&home_dir, root.path()),
            (discard_gen, posture),
            (&reference, &label),
        );
    }
}

fn prepare_discarded_then_kill(
    home_dir: &Path,
    ch_root: &Path,
    mutation_cut: &MutationCut,
    execution: &ExecutionRequest<'_, '_>,
    label: &str,
) -> u64 {
    prepare_prefix(home_dir, execution);
    let (mut s0, o0) =
        Session::start_with_build(home_dir, &ch_root.join("ch-0"), 0, Some(BUILD_PRIMARY));
    assert_eq!(
        (o0.initialized, o0.contacts),
        (0, 0),
        "{label}: pre-discard open"
    );
    let discard_gen = checkpoint_and_discard(&mut s0);
    close_expecting_discarded(&mut s0, label);
    mutation_cut.kill(&home_dir, (TARGET_KEY, TARGET_VAL), BUILD_PRIMARY, label);
    discard_gen
}

fn run_d14_recovery_stage(
    spec: &str,
    committed_ordinal: usize,
    reference: &ReferenceSnapshots,
    execution: &ExecutionRequest<'_, '_>,
) {
    let label = format!("recovery-stage-dims/{spec}");
    let root = tempfile::tempdir().unwrap();
    let home_dir = root.path().join("home");
    let committed_cut = Posture::Committed.mutation_cut(committed_ordinal);
    let discard_gen =
        prepare_discarded_then_kill(&home_dir, root.path(), &committed_cut, execution, &label);
    let orphan = (spec.strip_prefix("phys:") == Some(PhysStage::OrphansRemoved.label()))
        .then(|| leave_staged_orphan(&home_dir));
    kill_recovery_with_build_and_ctx(&home_dir, spec, Some(BUILD_SECONDARY), &label);
    if let Some(orphan) = orphan {
        assert!(
            !orphan.exists(),
            "{label}: orphan must be removed before the kill"
        );
    }
    verify_recovered_d14_session(
        (&home_dir, root.path()),
        (discard_gen, Posture::Committed),
        (reference, &label),
    );
}

fn verify_recovered_d14_session(
    paths: (&Path, &Path),
    expected: (u64, Posture),
    check: (&ReferenceSnapshots, &str),
) {
    let (home_dir, ch_root) = paths;
    let (discard_gen, posture) = expected;
    let (reference, label) = check;
    let (mut session, opened) =
        Session::start_with_build(home_dir, &ch_root.join("ch-1"), 0, Some(BUILD_TERTIARY));
    assert_eq!(
        (opened.initialized, opened.contacts),
        (0, 0),
        "{label}: post-kill reopen"
    );
    assert_cadence_discarded(&inspect_cadence(&mut session), &format!("{label}/reopen"));
    let mut map = HostOracleComparison::default();
    let reopened = opened.state.unwrap();
    let verdict =
        classify_and_verify_reopen(&mut map, &reopened, &reference.before, &reference.after)
            .unwrap_or_else(|e| panic!("{label}: post-kill divergence: {e:?}"));
    posture.assert_matches(&verdict, label);
    settle_drift_and_follow(
        &mut session,
        &mut map,
        &verdict,
        &reopened,
        reference,
        label,
    );
    close_normal(&mut session, Some(discard_gen), &format!("{label}/close"));
    let (mut fin, fin_open) =
        Session::start_with_build(home_dir, &ch_root.join("ch-2"), 0, Some(BUILD_PRIMARY));
    assert_eq!(
        (fin_open.initialized, fin_open.contacts),
        (0, 0),
        "{label}: final"
    );
    assert_cadence_checkpointed(&inspect_cadence(&mut fin), &format!("{label}/final"));
    comparison::compare(&mut map, &fin_open.state.unwrap(), &reference.after_follow)
        .unwrap_or_else(|e| panic!("{label}: final parity: {e:?}"));
    close_normal(&mut fin, None, &format!("{label}/final-close"));
}
