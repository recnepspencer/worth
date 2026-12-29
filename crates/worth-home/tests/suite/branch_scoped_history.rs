//! A branch's history views reach only commits of that branch: its head's
//! ancestry and the commits its undo can redo. Any other commit is refused
//! exactly as one that does not exist, so a reader of one branch learns
//! nothing of another's. A diff spans branches only from a view of the
//! other branch the same principal already holds.

use std::collections::BTreeSet;

use worth_authz::Ability;
use worth_home::{ForkNote, Home};
use worth_id::CommitId;
use worth_relational::{DurabilityPolicy, Error, MAIN};

use super::fixture::{admit, home, label, labelled, principal, SCOPE};

const READER: u64 = 70;

fn head(home: &Home, branch: worth_id::BranchId) -> CommitId {
    home.branch(branch).unwrap().head()
}

fn view_at(home: &Home, commit: CommitId) -> Result<(), Error> {
    home.view(MAIN, principal(READER), Some(commit)).map(|_| ())
}

fn diff_from(home: &Home, commit: CommitId) -> Result<(), Error> {
    let view = home.view(MAIN, principal(READER), None).unwrap();
    let from = home.view(MAIN, principal(READER), Some(commit))?;
    view.diff_from(&from).map(|_| ())
}

#[test]
fn another_branchs_commit_is_as_unknown_as_one_that_never_existed() {
    let home = home();
    admit(&home, principal(READER), SCOPE, &[Ability::Read]);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(fork, |tx| Ok(label(tx, "elsewhere", 1))).unwrap();
    let elsewhere = head(&home, fork);
    let never = CommitId::derive(&[], [7; 32]);
    for commit in [elsewhere, never] {
        assert_eq!(view_at(&home, commit), Err(Error::UnknownCommit(commit)));
        assert_eq!(diff_from(&home, commit), Err(Error::UnknownCommit(commit)));
    }
}

#[test]
fn a_branchs_own_and_redoable_commits_stay_viewable() {
    let home = home();
    admit(&home, principal(READER), SCOPE, &[Ability::Read]);
    let earlier = head(&home, MAIN);
    labelled(&home, "undone", 1);
    let undone = head(&home, MAIN);
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    for commit in [earlier, undone] {
        assert_eq!(view_at(&home, commit), Ok(()));
        assert_eq!(diff_from(&home, commit), Ok(()));
    }
}

#[test]
fn a_diff_from_a_view_of_another_branch_answers_what_differs_between_their_heads() {
    let home = home();
    admit(&home, principal(READER), SCOPE, &[Ability::Read]);
    let shared = labelled(&home, "shared", 1);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let only_there = home.act(fork, |tx| Ok(label(tx, "there", 2))).unwrap().0;
    let only_here = labelled(&home, "here", 3);
    let here = home.view(MAIN, principal(READER), None).unwrap();
    let there = home.view(fork, principal(READER), None).unwrap();
    let differ: BTreeSet<_> = (here.diff_from(&there).unwrap().into_iter())
        .map(|diff| (diff.entity, diff.before.is_some(), diff.after.is_some()))
        .collect();
    let expected = BTreeSet::from([(only_there, true, false), (only_here, false, true)]);
    assert_eq!(differ, expected, "{shared:?} is held alike by both heads");
}

#[test]
fn a_diff_from_another_principals_view_is_refused() {
    let home = home();
    admit(&home, principal(READER), SCOPE, &[Ability::Read]);
    labelled(&home, "n", 1);
    let other = home.view(MAIN, principal(READER + 1), None).unwrap();
    let view = home.view(MAIN, principal(READER), None).unwrap();
    assert_eq!(view.diff_from(&other).map(drop), Err(Error::ForeignView));
}

#[test]
fn a_revision_stays_within_the_pinned_commits_ancestry() {
    let home = home();
    let reader = principal(READER);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let ancestor = head(&home, MAIN);
    labelled(&home, "pinned", 1);
    let pinned = head(&home, MAIN);
    labelled(&home, "later", 2);
    let descendant = head(&home, MAIN);

    let view = home.view(MAIN, reader, Some(pinned)).unwrap();
    assert_eq!(view.revision(pinned).unwrap().commit(), pinned);
    assert_eq!(view.revision(ancestor).unwrap().commit(), ancestor);
    assert_eq!(
        view.revision(descendant).map(drop),
        Err(Error::UnknownCommit(descendant))
    );
}
