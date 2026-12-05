use super::*;

pub(in super::super) fn setup_history_chain(
    extra_commits: usize,
) -> (
    reference_test_fixture::RealReferenceFixture,
    TestOwner,
    Vec<Arc<crate::history::CompositeRuntimeWorldCommit>>,
    crate::history::ExplicitCommitHistoryProtectionObligation,
    crate::history::ExplicitCommitHistoryProtectionObligation,
) {
    let mut fx = reference_test_fixture::real_fixture(32, 32);
    let owner = TestOwner::new(fx.owner_inputs(
        crate::budget::RuntimeWorldBudgets::without_policy_limits(),
        RuntimeWorldClock::new(std::sync::Arc::new(
            worth_execution::time::TimeSampler::new(std::sync::Arc::new(
                worth_execution::time::ControlledTime::at_unix_secs(0),
            )),
        )),
    ))
    .unwrap();
    let RuntimeWorldBootstrapOutcome::Performed(performed) =
        owner.bootstrap_root(fx.bootstrap_intent())
    else {
        panic!("bootstrap denied");
    };
    let root_obs = performed.product_branch().clone();
    let basis = root_obs.basis().clone();
    let root = owner
        .state
        .history
        .lookup(root_obs.selected_commit())
        .unwrap();
    drop((performed, root_obs));
    let root_guard = owner
        .state
        .history
        .protect_explicit_commit(root.as_ref())
        .unwrap();
    let mut chain = vec![root];
    for _ in 0..extra_commits {
        let (commit_id, attempt_id) = {
            let mut ids = owner.state.identities.lock().unwrap();
            (
                ids.composite_commit().unwrap(),
                ids.publication_attempt().unwrap(),
            )
        };
        let commit = Arc::new(
            crate::history::CompositeRuntimeWorldCommit::from_ordinary_publication(
                commit_id,
                chain.last().unwrap().as_ref(),
                basis.clone(),
                attempt_id,
                &crate::publication::CompositeOwnerExecutionResults::retained(),
                None,
            )
            .unwrap(),
        );
        let pins = owner
            .state
            .retention
            .issue_publication(&basis)
            .unwrap()
            .fork_history(&basis)
            .unwrap();
        chain.push(owner.state.history.append(commit, pins).unwrap());
    }
    let tip_guard = owner
        .state
        .history
        .protect_explicit_commit(chain.last().unwrap().as_ref())
        .unwrap();
    (fx, owner, chain, root_guard, tip_guard)
}

pub(super) fn scripted_history_binding() -> crate::durability::WorldDurableHomeBinding {
    use worth_foundational::facade::{
        DurableWorldOwnerIdentity, HomeIdentity, HomeIncarnation, WorldOwnerSlotIdentity,
    };
    let owner = DurableWorldOwnerIdentity::from_recorded(
        HomeIdentity::from_observed_bytes([0x44; 16]).unwrap(),
        WorldOwnerSlotIdentity::from_recorded(0),
    );
    crate::durability::WorldDurableHomeBinding::from_admitted_adapter(
        owner,
        HomeIncarnation::from_recorded(1).unwrap(),
        [0x55; 32],
    )
}
