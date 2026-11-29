//! World-owned retirement retains component cleanup while readers hold history.
use super::*;
use worth_query_host::facade::product::{
    WorthQueryApplicationProductBranchCleanupDenial, WorthQueryProductBranch,
    WorthQueryProductBranchOwnerCleanupDenial,
};
use worth_query_testkit_document_retention::facade::document_retention_model::{
    host::{DocumentRetentionRuntime, RetentionProgramP0},
    readback::observe_head,
};

fn fork(host: &DocumentRetentionRuntime<RetentionProgramP0>) -> WorthQueryProductBranch {
    host.with_host_advancement(|phase| {
        let selected = host
            .runtime()
            .on_branch(host.current_world())
            .select(&phase)
            .unwrap();
        let candidate = host
            .runtime()
            .branches()
            .fork_expected(selected)
            .unwrap()
            .components(|parts| parts.fork_relational().reuse_exact_signal_basis())
            .create(&phase)
            .unwrap();
        candidate.branch()
    })
    .unwrap()
}

#[test]
fn retiring_a_branch_keeps_cleanup_pending_until_its_reader_drains() {
    let host = publish_on_first_program();
    let branch = fork(&host);
    let retained = observe_head(host.runtime(), branch);
    let failure = host
        .with_host_advancement(|phase| host.runtime().on_branch(branch).close(&phase).unwrap_err())
        .unwrap();
    let WorthQueryApplicationProductBranchCloseDenial::OwnerCleanupPending(failure) = failure
    else {
        panic!("a held reader retains cleanup custody");
    };
    assert!(matches!(
        failure.denial(),
        WorthQueryApplicationProductBranchCleanupDenial::Product(
            WorthQueryProductBranchOwnerCleanupDenial::WorldHistoryStillRetained
        )
    ));
    let still_blocked = failure.into_cleanup().retry().unwrap_err();
    assert!(matches!(
        still_blocked.denial(),
        WorthQueryApplicationProductBranchCleanupDenial::Product(
            WorthQueryProductBranchOwnerCleanupDenial::WorldHistoryStillRetained
        )
    ));
    drop(retained);
    still_blocked.into_cleanup().retry().unwrap();
    assert!(host.runtime().branches().pending_cleanup().is_empty());
}

#[test]
fn foreign_advancement_cannot_close_a_live_branch() {
    let host = publish_on_first_program();
    let foreign = publish_on_first_program();
    let branch = fork(&host);
    let failure = foreign
        .with_host_advancement(|phase| host.runtime().on_branch(branch).close(&phase).unwrap_err())
        .unwrap();
    assert!(matches!(
        failure,
        WorthQueryApplicationProductBranchCloseDenial::ForeignPhase
    ));
    assert_eq!(read_retention(host.runtime(), branch), SEED_RETENTION);
    host.with_host_advancement(|phase| host.runtime().on_branch(branch).close(&phase).unwrap())
        .unwrap();
    assert!(host.runtime().branches().pending_cleanup().is_empty());
}
