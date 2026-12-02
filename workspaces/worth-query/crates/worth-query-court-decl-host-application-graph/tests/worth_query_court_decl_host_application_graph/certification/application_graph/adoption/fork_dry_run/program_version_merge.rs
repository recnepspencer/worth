//! S22 and M17a: branches running different programs are refused a merge, both
//! ways and before anything moves, until both run the same one.
use super::*;
use worth_query_host::facade::{
    application_entry::WorthQueryBranchAdoptionPublicationOutcome as Adoption,
    branches::{BranchDenial, BranchName, MergeDenial, MergeOutcome, PreviewOutcome},
    WorthQueryUserFacingRefusal as _,
};

/// Adopt the second program on `branch` alone.
fn adopt_successor(world: &World, branch: WorthQueryProductBranch) {
    let scope = request_scope();
    let principal = authenticate_operator(world.home.primary_graph().installed_schema(), &scope);
    let target = *world
        .home
        .runtime()
        .supported_program::<RetentionProgramP1>()
        .expect("the second program is rostered")
        .owned_revision();
    let branches = world.home.branches();
    let requirements = branches
        .programs(branch, &principal, &scope)
        .compare(&target)
        .expect("the first program compares with the second");
    let prepared = branches
        .programs(branch, &principal, &scope)
        .adopt(&requirements)
        .expect("the operator may adopt")
        .prepare(64)
        .expect("the branch satisfies the second program");
    let Adoption::Performed(performed) = branches.adopt_program(&principal, &scope, prepared)
    else {
        panic!("the adoption publishes");
    };
    assert_eq!(performed.target(), &target);
}

fn refused_as_mismatch(
    world: &World,
    into: WorthQueryProductBranch,
    from: WorthQueryProductBranch,
) {
    let refused = world
        .branches(|branches| branches.preview_merge(into, from))
        .err()
        .expect("branches on two programs are refused");
    assert!(
        matches!(
            refused,
            BranchDenial::Merge(MergeDenial::ProgramVersionMismatch)
        ),
        "{refused:?}"
    );
    assert_eq!(
        refused.user_summary().code(),
        Some("query.execution.branch_merge.program_version_mismatch"),
    );
}

#[test]
fn branches_on_two_programs_merge_only_once_both_run_the_same_one() {
    on_each_medium(|world| {
        let main = world.main();
        let side = world.branches(|branches| {
            let at = branches.observe(main).unwrap().revision();
            branches
                .create_branch(main, &BranchName::new("side").unwrap(), at)
                .unwrap()
                .branch()
        });
        assert_eq!(
            world.set(side, SHARED, 0x9175_6001),
            RetentionVerdict::Performed(SHARED)
        );
        let before = world.read(main);
        adopt_successor(&world, main);
        let at = world.branches(|branches| branches.observe(main).unwrap().revision());

        refused_as_mismatch(&world, main, side);
        refused_as_mismatch(&world, side, main);
        assert_eq!(
            world.branches(|branches| branches.observe(main).unwrap().revision()),
            at,
            "nothing moved"
        );
        assert_eq!(world.read(main), before);

        adopt_successor(&world, side);
        let merged = world.branches(|branches| {
            let PreviewOutcome::Preview(plan) = branches.preview_merge(main, side).unwrap() else {
                panic!("the side's edit is a change to merge");
            };
            branches.merge(main, side, plan.review().unwrap())
        });
        assert!(
            matches!(merged, Ok(MergeOutcome::Merged { .. })),
            "{merged:?}"
        );
        assert_eq!(world.read(main), SHARED);
        assert_eq!(
            world.set(main, P1_ONLY, 0x9175_6002),
            RetentionVerdict::Performed(P1_ONLY),
            "the merged main runs the second program"
        );

        let world = world.reopened(true);
        assert_eq!(world.read(world.main()), P1_ONLY);
    });
}
