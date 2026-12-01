//! Serving-root advancement shares the merge participant's exact branch custody.
use super::*;
use worth_query_host::facade::branches::BranchAbility;
use worth_query_host::facade::forks::ForkDenial;

#[test]
fn fast_forward_waits_for_work_on_the_serving_root_and_the_candidate() {
    let room = Stockroom::open(Some(home_path("fast-forward-custody")), 0);
    let root = room.main();
    let candidate = room.cut(root, "candidate");
    room.edit(candidate, "bolt", Edit::Receive(5));
    let session = room.session();
    let revision = room.revision(candidate);
    for branch in [root, candidate] {
        let writer = room.session().on_branch(branch);
        let scope = writer.fresh_scope();
        let request = writer.request(&scope);
        let operation = request
            .mutate(edit_intent())
            .without_source()
            .idempotency_owned(120)
            .map_err(|(_, _, cause)| cause)
            .unwrap()
            .retain_durable_operation::<StockProgram, EditStockAction>(
                &request,
                room.home.runtime(),
            )
            .map_err(|(_, cause)| cause)
            .unwrap();
        let denial = session
            .branches()
            .fast_forward(candidate, revision)
            .unwrap_err();
        assert_eq!(
            denial.user_summary().code(),
            Some("query.host.root_fast_forward.obligation_unsettled")
        );
        assert_eq!(room.main(), root);
        operation
            .close_unexecuted(&request)
            .map_err(|(_, cause)| cause)
            .unwrap();
    }
    assert_eq!(
        session
            .branches()
            .fast_forward(candidate, revision)
            .unwrap(),
        root
    );
    assert_eq!(room.main(), candidate);
}

#[test]
fn a_scoped_principal_cannot_probe_fork_maintenance() {
    on_each_medium("maintenance-disclosure", |room| {
        assert!(matches!(
            room.session_of("counsel").branches().maintain_forks(),
            Err(ForkDenial::Origin(BranchDenial::AbilityDenied(
                BranchAbility::ReadBranches
            )))
        ));
        assert_eq!(
            room.session().branches().maintain_forks().unwrap().draining,
            0
        );
    });
}
