//! A branch's history views reach only commits of that branch: its head's
//! ancestry and the commits its undo can redo. Any other commit is refused
//! exactly as one that does not exist, so a reader of one branch learns
//! nothing of another's.

use worth_authz::Ability;
use worth_id::CommitId;
use worth_relational::{no_note, DurabilityPolicy, Error, Home, MAIN};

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
    view.diff_from(commit).map(|_| ())
}

#[test]
fn another_branchs_commit_is_as_unknown_as_one_that_never_existed() {
    let home = home();
    admit(&home, principal(READER), SCOPE, &[Ability::Read]);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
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
    home.undo(MAIN, None).unwrap();
    for commit in [earlier, undone] {
        assert_eq!(view_at(&home, commit), Ok(()));
        assert_eq!(diff_from(&home, commit), Ok(()));
    }
}
