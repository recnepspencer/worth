use super::*;

pub(in super::super) fn assert_branch_revision(
    home: &Home,
    branch: WorthQueryProductBranch,
    expected: &ApplicationProgramRevision,
    label: &str,
) {
    let host = home.runtime();
    host.with_host_advancement(|phase| {
        let selected = host.runtime().on_branch(branch).select(&phase).unwrap();
        assert_eq!(
            selected.inspect_selected_program().unwrap().revision(),
            expected,
            "{label}"
        );
    })
    .unwrap();
}

/// Traverses durable branch-local history oldest-to-newest and asserts exactly
/// one P0 -> P1 adoption transition matching `expected_commit`.
pub(in super::super) fn assert_single_p0_to_p1_occurrence(
    home: &Home,
    branch: WorthQueryProductBranch,
    expected_history_len: Option<usize>,
    expected_commit: ExpectedAdoptionCommit<'_>,
    label: &str,
) -> (usize, CompositeCommitIdentity) {
    let host = home.runtime();
    let p0 = *host.owned_revision();
    let p1 = *host
        .supported_program::<RetentionProgramP1>()
        .unwrap()
        .owned_revision();
    let mut oldest_first: Vec<(CompositeCommitIdentity, ApplicationProgramRevision)> = host
        .with_host_advancement(|phase| {
            let history = host
                .runtime()
                .branches()
                .history(&phase, branch, None)
                .unwrap();
            assert!(
                history.is_complete(),
                "{label}: full branch history must be traversed"
            );
            history
                .entries()
                .map(|entry| {
                    let commit = entry.selected_commit().clone();
                    let rev = *history
                        .select(&phase, &entry)
                        .unwrap()
                        .inspect_selected_program()
                        .unwrap()
                        .revision();
                    (commit, rev)
                })
                .collect()
        })
        .unwrap();
    oldest_first.reverse();
    if let Some(expected_len) = expected_history_len {
        assert_eq!(
            oldest_first.len(),
            expected_len,
            "{label}: branch history length parity"
        );
    }
    assert_eq!(
        oldest_first.first().map(|(_, r)| r),
        Some(&p0),
        "{label}: branch starts on P0"
    );
    assert_eq!(
        oldest_first.last().map(|(_, r)| r),
        Some(&p1),
        "{label}: branch ends on P1"
    );
    let mut transitions = Vec::new();
    for pair in oldest_first.windows(2) {
        if pair[0].1 != pair[1].1 {
            transitions.push((pair[0].1, pair[1].1, pair[1].0.clone()));
        }
    }
    assert_eq!(
        transitions.len(),
        1,
        "{label}: expected exactly one program transition: {transitions:?}"
    );
    let (from, to, commit) = &transitions[0];
    assert_eq!(
        (from, to),
        (&p0, &p1),
        "{label}: single transition must be P0 -> P1"
    );
    match expected_commit {
        ExpectedAdoptionCommit::Any => {}
        ExpectedAdoptionCommit::Live(exp) => {
            assert_eq!(commit, exp, "{label}: commit matches receipt")
        }
        ExpectedAdoptionCommit::Durable(exp) => assert_eq!(
            (commit.owner_identity().durable(), commit.ordinal()),
            (Some(exp.owner()), exp.ordinal()),
            "{label}: commit matches recorded prefix"
        ),
    }
    (oldest_first.len(), commit.clone())
}

pub(in super::super) fn verify_p1_and_close(
    home: Home,
    execution: worth_execution::ExecutionRequest<'_, '_>,
    location: &Path,
    expected_commits: usize,
    expected_history_len: usize,
    expected_adoption_commit: ExpectedAdoptionCommit<'_>,
    label: &str,
) {
    let host = home.runtime();
    let branch = host.current_world();
    let p0 = *host.owned_revision();
    let p1 = *host
        .supported_program::<RetentionProgramP1>()
        .unwrap()
        .owned_revision();
    assert_eq!(
        read_retention(host.runtime(), branch),
        SEED_RETENTION,
        "{label}: seeded value before probes"
    );
    assert_branch_revision(&home, branch, &p1, label);
    assert_eq!(
        host.runtime()
            .world_history_snapshot_for_test()
            .installed_commits(),
        expected_commits,
        "{label}: installed commit parity before probes"
    );
    let (_, adopted_commit) = assert_single_p0_to_p1_occurrence(
        &home,
        branch,
        Some(expected_history_len),
        expected_adoption_commit,
        label,
    );
    home.close(&execution)
        .unwrap_or_else(|cause| panic!("{label}: pre-probe close: {cause:?}"))
        .reclaim();

    // Reopen BEFORE overwriting to verify recovered data, revision and single occurrence survive cleanly.
    let durable_adopted = DurableCompositeCommitIdentity::from_recorded(
        adopted_commit
            .owner_identity()
            .durable()
            .expect("Home adoption commit is durable"),
        adopted_commit.ordinal(),
    );
    let verified = open_home(location, false, execution, None);
    let v_host = verified.runtime();
    let v_branch = v_host.current_world();
    assert_eq!(
        read_retention(v_host.runtime(), v_branch),
        SEED_RETENTION,
        "{label}: seeded value after reopen before probes"
    );
    assert_branch_revision(&verified, v_branch, &p1, label);
    assert_eq!(
        v_host
            .runtime()
            .world_history_snapshot_for_test()
            .installed_commits(),
        expected_commits,
        "{label}: installed commit parity after reopen"
    );
    assert_single_p0_to_p1_occurrence(
        &verified,
        v_branch,
        Some(expected_history_len),
        ExpectedAdoptionCommit::Durable(durable_adopted),
        label,
    );
    assert!(
        v_host.retire_program_support(&execution, &p0).is_ok(),
        "{label}: P0 retires after adoption"
    );
    assert_eq!(
        settle(set_retention(v_host, v_branch, 3, 0xA400)),
        RetentionVerdict::violated("document-retention-v2"),
        "{label}"
    );
    assert_eq!(
        settle(set_retention(v_host, v_branch, 15, 0xA401)),
        RetentionVerdict::Performed(15),
        "{label}"
    );
    verified
        .close(&execution)
        .unwrap_or_else(|cause| panic!("{label}: post-probe close: {cause:?}"))
        .reclaim();

    let reopened = open_home(location, false, execution, None);
    assert_eq!(
        read_retention(
            reopened.runtime().runtime(),
            reopened.runtime().current_world()
        ),
        15,
        "{label}"
    );
    reopened
        .close(&execution)
        .unwrap_or_else(|cause| panic!("{label}: final close: {cause:?}"))
        .reclaim();
}
