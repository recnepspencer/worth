//! A branch is deleted only while it is still the one its deleter looked
//! at: the same branch, at the same head, shared with the same principals.
//! Whatever changed it first keeps it, with its name and its rows.

use std::sync::Barrier;
use worth_query_ops::OpsSessionBranchesExt;
use worth_query_ops::OpsSessionExt;

use worth_query_decl::{Ability, BranchProtection};
use worth_query_host::{
    BranchHead, BranchId, Error, GrantTarget, Home, RefusalKind, Session, SnapshotRead, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::ExpectedSharingToken;

use super::super::fixture::{
    config, grant, open_on, principal, ram_home, Cad, PartsByName, EDITOR, OWNER, VIEWER,
};
use super::insert;

/// What a session saw of the branch it stood on.
struct Seen {
    branch: BranchId,
    head: BranchHead,
    sharing: ExpectedSharingToken,
}

fn look(at: &Session<Cad>) -> Seen {
    Seen {
        branch: at.current_branch().unwrap(),
        head: at.branch_head().unwrap(),
        sharing: at.expected_sharing().unwrap(),
    }
}

fn delete(by: &Session<Cad>, seen: &Seen) -> Result<(), Error> {
    by.branches()
        .delete_expected(seen.branch, &seen.head, &seen.sharing)
}

/// An owner's session on `MAIN` and another on its new branch `draft`.
fn drafting(home: &Home<Cad>) -> (Session<Cad>, Session<Cad>) {
    let who = principal(home, "ada", OWNER);
    let (main, draft) = (home.session(who).unwrap(), home.session(who).unwrap());
    let branch = main.branches().create("draft").unwrap();
    draft.branches().switch(branch).unwrap();
    (main, draft)
}

fn parts(session: &Session<Cad>) -> usize {
    let page = session.pin().unwrap().query(PartsByName).unwrap();
    page.rows().len()
}

fn code(refused: Result<(), Error>) -> &'static str {
    refused.unwrap_err().spec().code
}

#[test]
fn a_branch_reusing_the_name_is_never_deleted_for_the_one_looked_at() {
    let home = ram_home();
    let (main, draft) = drafting(&home);
    let seen = look(&draft);
    draft.branches().switch(MAIN).unwrap();
    main.branches().delete("draft").unwrap();
    let replacement = main.branches().create("draft").unwrap();
    draft.branches().switch(replacement).unwrap();
    let kept = draft.branch_head().unwrap();
    // Forked at the same commit, so only its identity tells it apart.
    assert_eq!(kept.head(), seen.head.head());

    let gone = delete(&main, &seen).unwrap_err();
    assert_eq!(gone.kind(), RefusalKind::Authz);
    let mistaken = Seen {
        branch: replacement,
        ..seen
    };
    let refused = delete(&main, &mistaken);
    assert!(
        matches!(refused, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"),
        "{refused:?}"
    );
    assert_eq!(main.branches().lookup("draft").unwrap(), replacement);
    assert_eq!(draft.branch_head().unwrap(), kept);
}

#[test]
fn a_commit_landing_after_the_look_keeps_the_branch() {
    let home = ram_home();
    let (main, draft) = drafting(&home);
    let seen = look(&draft);
    insert(&draft, "late").unwrap();
    let refused = delete(&main, &seen);
    assert!(
        matches!(refused, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"),
        "{refused:?}"
    );
    assert_eq!(main.branches().lookup("draft").unwrap(), seen.branch);
    assert_eq!(parts(&draft), 1);
    // An undo returns to the commit looked at, but not to the branch
    // looked at: its future is now another's work.
    draft.history().undo(&draft.branch_head().unwrap()).unwrap();
    assert_eq!(draft.branch_head().unwrap().head(), seen.head.head());
    assert_eq!(code(delete(&main, &seen)), "REL_HEAD_MOVED");
    delete(&main, &look(&draft)).unwrap();
    assert!(main.branches().lookup("draft").is_err());
}

#[test]
fn a_change_of_who_shares_the_branch_after_the_look_keeps_it() {
    let home = ram_home();
    let (main, draft) = drafting(&home);
    let seen = look(&draft);
    let bo = principal(&home, "bo", VIEWER);
    let shared = GrantTarget::Branch(seen.branch);
    grant(&home, ("bo@draft", bo), VIEWER, shared);
    // The grant moved no head, which alone would have let the deletion by.
    assert_eq!(draft.branch_head().unwrap(), seen.head);
    assert_eq!(code(delete(&main, &seen)), "REL_SHARING_MOVED");

    let seen = look(&draft);
    let governance = worth_query_ops::OpsHome::new(&home).governance();
    let label = worth_query_host::grant_named(b"bo@draft");
    home.govern(|tx| tx.revoke(shared, label)).unwrap();
    assert_eq!(code(delete(&main, &seen)), "REL_SHARING_MOVED");

    let seen = look(&draft);
    let distinct = BranchProtection::open().require_distinct_approver();
    governance.protect(seen.branch, distinct).unwrap();
    assert_eq!(code(delete(&main, &seen)), "REL_HEAD_MOVED");

    // The draft's own commits, and grants on other branches, share it with
    // nobody new: the look at its sharing stands across them.
    let sharing = draft.expected_sharing().unwrap();
    insert(&draft, "own").unwrap();
    grant(
        &home,
        ("bo again", bo),
        &[Ability::Write],
        GrantTarget::Branch(MAIN),
    );
    let seen = Seen {
        sharing,
        ..look(&draft)
    };
    delete(&main, &seen).unwrap();
}

#[test]
fn a_racing_commit_and_deletion_never_both_land() {
    let home = ram_home();
    let (main, draft) = drafting(&home);
    let (mut committed, mut deleted) = (0, 0);
    // How long the deletion holds back. Each round moves it towards the
    // other outcome, so the two keep meeting at the publication itself.
    let mut held = 64_u64;
    for round in 0..600 {
        let seen = look(&draft);
        let before = parts(&draft);
        let start = Barrier::new(2);
        let (commit, deletion) = std::thread::scope(|scope| {
            let commit = scope.spawn(|| {
                start.wait();
                insert(&draft, "raced")
            });
            start.wait();
            for _ in 0..held {
                std::hint::spin_loop();
            }
            let deletion = delete(&main, &seen);
            (commit.join().unwrap(), deletion)
        });
        match (commit, deletion) {
            (Ok(()), Err(ref __e)) if __e.code() == "REL_HEAD_MOVED" => {
                committed += 1;
                held = held * 7 / 8;
                assert_eq!(main.branches().lookup("draft").unwrap(), seen.branch);
                assert_eq!(parts(&draft), before + 1);
                delete(&main, &look(&draft)).unwrap();
            }
            (Err(_), Ok(())) => {
                deleted += 1;
                held = held * 9 / 8 + 8;
            }
            both => panic!("round {round}: exactly one must land, got {both:?}"),
        }
        assert!(main.branches().lookup("draft").is_err());
        draft.branches().switch(MAIN).unwrap();
        let next = main.branches().create("draft").unwrap();
        draft.branches().switch(next).unwrap();
    }
    assert!(
        committed > 0 && deleted > 0,
        "the race never met: {committed} committed, {deleted} deleted"
    );
}

#[test]
fn a_hidden_branch_refuses_a_deletion_exactly_as_an_absent_one() {
    let home = ram_home();
    let (main, draft) = drafting(&home);
    let bo = principal(&home, "bo", OWNER);
    let shared = GrantTarget::Branch(draft.current_branch().unwrap());
    grant(&home, ("bo@draft", bo), OWNER, shared);
    let bo = home.session(bo).unwrap();
    bo.branches()
        .switch(draft.current_branch().unwrap())
        .unwrap();
    let seen = look(&bo);
    bo.branches().switch(MAIN).unwrap();
    // Bo is shut out holding tokens a commit has since made stale, and
    // keeps `Delete` without `Enter`.
    insert(&draft, "unseen").unwrap();
    let id = worth_query_host::grant_named(b"bo@draft");
    let delete_only = worth_query_decl::Rights::of(&[Ability::Delete]);
    let narrowed = worth_query_host::Grant::allow(id, bo.principal(), delete_only, shared);
    home.govern(|tx| tx.grant(&narrowed)).unwrap();
    let hidden = delete(&bo, &seen).unwrap_err();
    main.branches().delete("draft").unwrap();
    let absent = delete(&bo, &seen).unwrap_err();
    assert_eq!(format!("{hidden:?}"), format!("{absent:?}"));
    let missing = worth_authz::Error::MissingRight {
        principal: bo.principal(),
        ability: Ability::Enter,
        target: shared,
    };
    assert!(
        matches!(worth_query_runtime::error_inner(&hidden), worth_query_runtime::ErrorInner::Authz(refused) if **refused == missing),
        "{hidden:?}"
    );
}

#[test]
fn matching_tokens_stand_in_for_no_right_protection_or_name() {
    let home = ram_home();
    let (main, draft) = drafting(&home);
    // Entering the branch hands out tokens, not the right to delete it.
    let editor = principal(&home, "editor", EDITOR);
    let on_draft = GrantTarget::Branch(draft.current_branch().unwrap());
    grant(&home, ("editor@draft", editor), EDITOR, on_draft);
    let editor = home.session(editor).unwrap();
    let refused = delete(&editor, &look(&draft)).unwrap_err();
    assert_eq!(refused.kind(), RefusalKind::Authz);

    let guarded = BranchProtection::open().forbid_delete();
    let governance = worth_query_ops::OpsHome::new(&home).governance();
    governance
        .protect(draft.current_branch().unwrap(), guarded)
        .unwrap();
    let refused = delete(&main, &look(&draft)).unwrap_err();
    assert_eq!(refused.kind(), RefusalKind::Protection);
    assert_eq!(code(delete(&main, &look(&main))), "REL_MAIN_BRANCH");

    // An undone future belongs to its line's history, not to whoever
    // copied `Delete` onto it.
    insert(&main, "undone").unwrap();
    main.history().undo(&main.branch_head().unwrap()).unwrap();
    let line = main.history().lines().unwrap()[0].line();
    draft.branches().switch(line).unwrap();
    assert_eq!(code(delete(&main, &look(&draft))), "REL_SCHEMA");
    assert_eq!(main.history().lines().unwrap().len(), 1);
}

#[test]
fn a_reopened_home_holds_the_whole_deletion_or_none_of_it() {
    // Recovered from the journal alone, then from a closing checkpoint.
    for closed in [false, true] {
        let disk = RamDisk::new();
        let home = open_on(RamMedia::new(&disk), config());
        let (main, draft) = drafting(&home);
        let kept = main.branches().create("kept").unwrap();
        let gone = look(&draft);
        draft.branches().switch(kept).unwrap();
        let stale = look(&draft);
        insert(&draft, "late").unwrap();
        let head = draft.branch_head().unwrap();
        delete(&main, &gone).unwrap();
        assert_eq!(code(delete(&main, &stale)), "REL_HEAD_MOVED");
        let who = main.principal();
        drop((main, draft));
        if closed {
            home.close().unwrap();
        }
        drop(home);

        let home = open_on(RamMedia::new(&disk), config());
        let ada = home.session(who).unwrap();
        let branches = ada.branches();
        assert_eq!(branches.list("").unwrap(), [("kept".to_owned(), kept)]);
        let refused = branches.switch(gone.branch).unwrap_err();
        assert_eq!(refused.kind(), RefusalKind::Authz);
        ada.branches().switch(kept).unwrap();
        assert_eq!(ada.branch_head().unwrap(), head);
        assert_eq!(parts(&ada), 1);
        // The refused tokens are still stale, and the freed name is free.
        assert_eq!(code(delete(&ada, &stale)), "REL_HEAD_MOVED");
        assert_ne!(branches.create("draft").unwrap(), gone.branch);
    }
}
