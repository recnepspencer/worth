//! A branch the home does not hold and a branch the principal may not
//! enter refuse alike, through every front door that names a branch: the
//! refusal names the branch asked about and the ability that was missing,
//! and nothing else, so it never tells which of the two the branch is.

use worth_query_decl::Ability;
use worth_query_host::{
    BranchId, DurabilityPolicy, Error, ForkGrantCeiling, GrantTarget, Session, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::OpsSessionBranchesExt;

use super::fixture::{config, editor_home, entrant, grant, open_on, principal, Cad, EDITOR};

/// The ability a refusal says `who` lacked on `branch`, after checking it
/// names that principal and that branch and nothing else.
fn missing<T: std::fmt::Debug>(
    result: Result<T, Error>,
    who: worth_query_decl::EntityId,
    branch: BranchId,
) -> Ability {
    let Err(worth_query_runtime::ErrorInner::Authz(refused)) =
        result.as_ref().map_err(worth_query_runtime::error_inner)
    else {
        panic!("not an existence-blind refusal: {result:?}");
    };
    let worth_authz::Error::MissingRight {
        principal,
        ability,
        target,
    } = **refused
    else {
        panic!("not an existence-blind refusal: {refused:?}");
    };
    assert_eq!((principal, target), (who, GrantTarget::Branch(branch)));
    ability
}

/// What each branch-naming front door answers `stranger` about `branch`.
fn probes(stranger: &Session<Cad>, branch: BranchId) -> Vec<Ability> {
    let who = stranger.principal();
    let branches = stranger.branches();
    let commit = stranger.pin().unwrap().commit();
    vec![
        missing(branches.tag(branch, 0), who, branch),
        missing(
            branches
                .ref_transaction()
                .unwrap()
                .pin(
                    "release",
                    worth_query_decl::lowering::RefOrigin::LandedCommit,
                )
                .tag(0, None, worth_query_decl::lowering::RefOrigin::LandedCommit)
                .protect(branch, worth_query_decl::BranchProtection::open())
                .merge(branch, None, None)
                .map(drop),
            who,
            branch,
        ),
        missing(
            branches
                .ref_transaction()
                .unwrap()
                .protect(branch, worth_query_decl::BranchProtection::open())
                .publish(None)
                .map(drop),
            who,
            branch,
        ),
        missing(
            branches.change_tag(branch, 0, worth_query_ops::TagChange::Create(commit)),
            who,
            branch,
        ),
        missing(branches.switch(branch), who, branch),
        missing(branches.is_speculative(branch), who, branch),
        missing(branches.protection(branch), who, branch),
        missing(
            branches.review(worth_query_host::ReviewTarget::Merge(branch)),
            who,
            branch,
        ),
        missing(
            branches
                .governed(
                    worth_query_host::BranchIntent {
                        source_pinned: true,
                        ..Default::default()
                    },
                    None,
                )
                .ref_transaction()
                .unwrap()
                .review(branch),
            who,
            branch,
        ),
    ]
}

#[test]
fn an_unknown_branch_refuses_exactly_as_one_the_principal_may_not_enter() {
    let (home, editor) = editor_home();
    // Forked before the stranger is registered, so it carries none of the
    // stranger's grants on main.
    let hidden = editor.branches().create("hidden").unwrap();
    let scratch = editor
        .branches()
        .fork(
            "scratch",
            DurabilityPolicy::MemoryOnly,
            ForkGrantCeiling::inherit_all(),
        )
        .unwrap();
    // Held open, so the branch is live while it is probed.
    let gesture = editor.begin_gesture().unwrap();
    let unknown = BranchId::new(hidden.get() + 1_000);
    let head = editor.pin().unwrap().commit();
    editor
        .branches()
        .change_tag(hidden, 0, worth_query_ops::TagChange::Create(head))
        .unwrap();
    let stranger = entrant(&home, "stranger");
    // It may merge into main, so previewing a merge from a branch asks
    // only about that branch.
    let merges = ("stranger merges", stranger);
    grant(&home, merges, &[Ability::Merge], GrantTarget::Branch(MAIN));
    let stranger = home.session(stranger).unwrap();
    let through_hidden = probes(&stranger, hidden);
    for other in [unknown, scratch, gesture.current_branch().unwrap()] {
        assert_eq!(through_hidden, probes(&stranger, other));
    }
    // Both are still there, and speculative, to a reader who may enter.
    for live in [scratch, gesture.current_branch().unwrap()] {
        assert!(editor.branches().is_speculative(live).unwrap());
    }
    assert_eq!(through_hidden[0], Ability::Enter);
    assert!(stranger.branches().lookup("hidden").is_err());
}

#[test]
fn a_session_shut_out_of_its_own_line_learns_nothing_of_another() {
    let (home, editor) = editor_home();
    let hidden = editor.branches().create("hidden").unwrap();
    let unknown = BranchId::new(hidden.get() + 1_000);
    let stranger = entrant(&home, "stranger");
    let session = home.session(stranger).unwrap();
    // The stranger loses Enter on main, the line its session stands on.
    let seen = session.branch_head().unwrap();
    let id = worth_query_host::grant_named(b"stranger@main");
    home.govern(|tx| tx.revoke(GrantTarget::Branch(MAIN), id))
        .unwrap();
    let undo = &session;
    for line in [hidden, unknown] {
        assert_eq!(
            missing(undo.history().checkout(line), stranger, line),
            Ability::Enter
        );
    }
    assert!(undo.history().futures(&seen).unwrap().is_empty());
}

#[test]
fn a_session_shut_out_of_its_own_line_learns_nothing_of_a_truncated_one() {
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        config().delivery(worth_query_open::DeliveryPolicy {
            recent_steps: 1,
            ..Default::default()
        }),
    );
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let set = |y: i64| {
        let name = format!("bolt {y}");
        editor
            .act(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text(&name),
                x: 0,
                y,
            })
            .unwrap();
    };
    set(0);
    editor
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    let truncated = editor.history().lines().unwrap()[0].line();
    editor.history().checkout(truncated).unwrap();
    set(9);
    editor.history().checkout(MAIN).unwrap();
    let offers = editor
        .history()
        .futures(&editor.branch_head().unwrap())
        .unwrap();
    let offer = offers.iter().find(|o| o.line() == truncated).unwrap();
    for y in 1..4 {
        set(y);
        editor
            .history()
            .undo(&editor.branch_head().unwrap())
            .unwrap();
    }
    let lines = editor.history().lines().unwrap();
    assert!(
        lines.iter().all(|line| line.line() != truncated),
        "{lines:?}"
    );
    let stale = editor.history().redo_to(offer).unwrap_err();
    assert_eq!(stale.code(), "REL_HEAD_MOVED");
    assert_eq!(stale.head_moved_branch(), Some(MAIN));
    let stranger = entrant(&home, "stranger");
    let session = home.session(stranger).unwrap();
    let seen = session.branch_head().unwrap();
    let id = worth_query_host::grant_named(b"stranger@main");
    home.govern(|tx| tx.revoke(GrantTarget::Branch(MAIN), id))
        .unwrap();
    let unknown = BranchId::new(truncated.get() + 1_000);
    let undo = &session;
    for line in [truncated, unknown] {
        assert_eq!(
            missing(undo.history().checkout(line), stranger, line),
            Ability::Enter
        );
    }
    assert_eq!(
        missing(undo.history().redo_to(offer), stranger, truncated),
        Ability::Enter
    );
    assert!(undo.history().futures(&seen).unwrap().is_empty());
}
