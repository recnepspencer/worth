use super::*;

pub(super) fn assert_reopened_retention(
    home: Home,
    loc: &Path,
    execution: worth_execution::ExecutionRequest<'_, '_>,
    branches: [WorthQueryProductBranch; 2],
    mode: &str,
) {
    let host = home.runtime();
    for (idx, branch) in branches.into_iter().enumerate() {
        assert_eq!(
            settle(set_retention(host, branch, 3, 0xB600 + idx as u64)),
            RetentionVerdict::violated("document-retention-v2"),
            "{mode}"
        );
        let target_val = 15 + idx as u64;
        assert_eq!(
            settle(set_retention(host, branch, target_val, 0xB700 + idx as u64)),
            RetentionVerdict::Performed(target_val),
            "{mode}"
        );
    }
    home.close(&execution).unwrap().reclaim();

    let reopened = open_home(loc, false, execution, None);
    assert_eq!(
        [
            read_retention(reopened.runtime().runtime(), two_branches(&reopened).0),
            read_retention(reopened.runtime().runtime(), two_branches(&reopened).1),
        ],
        [15, 16],
        "{mode}: per-branch P1 values persist across reopen"
    );
    assert!(reopened
        .runtime()
        .with_host_advancement(|phase| reopened
            .runtime()
            .runtime()
            .readmit_stopped_branch_set_adoptions(&phase)
            .unwrap())
        .unwrap()
        .is_empty());
    reopened.close(&execution).unwrap().reclaim();
}
