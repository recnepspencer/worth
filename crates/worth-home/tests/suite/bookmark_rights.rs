//! Taking a bookmark, opening a line from one and removing one move the
//! history of the line it was taken on, so a principal needs the right to
//! commit there: no right to fork or delete stands in for it, and none on
//! the pin does while that line stands. Once the line is gone its pin,
//! which keeps the grants it inherited, answers for it.

use worth_authz::{Ability, BranchProtection, Grant, GrantTarget, Rights};
use worth_home::{DeleteNote, ForkNote, ForkPlan, ForkProtection, Home};
use worth_id::{BranchId, EntityId, TableId};
use worth_relational::{DurabilityPolicy, Error, Sharing, MAIN};

use super::fixture::{home, labelled, principal};

const WHO: EntityId = principal(7);

/// A home whose branch `line`, forked from `main`, was bookmarked.
struct Marked {
    home: Home,
    line: BranchId,
    pin: BranchId,
}

fn history(by: Option<EntityId>) -> ForkPlan {
    ForkPlan {
        protection: ForkProtection::HistoryLine,
        by,
        ..DurabilityPolicy::PowerLossDurable.into()
    }
}

/// Gives [`WHO`] exactly `abilities` on `branch`.
fn allow(home: &Home, branch: BranchId, abilities: &[Ability]) {
    let id = EntityId::new(TableId::new(95), branch.get(), 0);
    let on = GrantTarget::Branch(branch);
    home.act(MAIN, |tx| match abilities {
        [] => tx.revoke(on, id),
        held => tx.grant(&Grant::allow(id, WHO, Rights::of(held), on)),
    })
    .unwrap();
}

impl Marked {
    /// [`WHO`] held `inherited` on the line when it was bookmarked, so the
    /// pin keeps it.
    fn new(inherited: &[Ability]) -> Self {
        let home = home();
        home.act(MAIN, |tx| tx.set_principal(WHO, true)).unwrap();
        labelled(&home, "part", 1);
        let line = home
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap();
        allow(&home, line, inherited);
        let mark = ForkNote::Bookmark("mark".into());
        let pin = home.fork(line, history(None), mark).unwrap();
        Self { home, line, pin }
    }

    /// The operations on the bookmark, each with whether it was allowed.
    fn asked(&self) -> [bool; 2] {
        let note = ForkNote::HistoryLine {
            parent: self.line,
            forked_at: None,
        };
        let returned = self.home.fork(self.pin, history(Some(WHO)), note);
        let note = DeleteNote::Bookmark("mark".into());
        let removed = self.home.delete_branch(self.pin, Some(WHO), note);
        [allowed(returned), allowed(removed)]
    }
}

#[track_caller]
fn allowed<T>(answer: Result<T, Error>) -> bool {
    match answer {
        Ok(_) => true,
        Err(Error::Authz(worth_authz::Error::MissingRight {
            ability: Ability::Commit,
            ..
        })) => false,
        Err(other) => panic!("refused for another reason: {other:?}"),
    }
}

const BESIDES_COMMIT: &[Ability] = &[
    Ability::Enter,
    Ability::Fork,
    Ability::Delete,
    Ability::Merge,
    Ability::Protect,
];

#[test]
fn a_bookmark_answers_to_commit_on_the_line_it_was_taken_on() {
    for (on_line, on_pin, expected) in [
        (&[Ability::Commit][..], &[][..], true),
        (BESIDES_COMMIT, &[Ability::Commit], false),
    ] {
        let marked = Marked::new(on_pin);
        allow(&marked.home, marked.line, on_line);
        let taken = ForkNote::Bookmark("another".into());
        let taken = marked.home.fork(marked.line, history(Some(WHO)), taken);
        assert_eq!(allowed(taken), expected);
        assert_eq!(marked.asked(), [expected; 2]);
    }
}

#[test]
fn a_bookmark_of_a_deleted_line_answers_to_commit_on_its_pin() {
    for (inherited, expected) in [(&[Ability::Commit][..], true), (BESIDES_COMMIT, false)] {
        let marked = Marked::new(inherited);
        let gone = marked
            .home
            .delete_branch(marked.line, None, DeleteNote::None);
        gone.unwrap();
        assert_eq!(marked.asked(), [expected; 2]);
    }
}

/// A protection that only admits merges refuses these as it refuses a commit.
#[test]
fn a_line_closed_to_direct_writes_closes_its_bookmarks_and_gestures() {
    let marked = Marked::new(&[Ability::Commit]);
    let closed = BranchProtection::open().forbid_direct_writes();
    marked
        .home
        .set_sharing(marked.line, Sharing::Shared(closed), None)
        .unwrap();
    assert_eq!(marked.asked(), [false; 2]);
    let gesture = marked.home.begin_gesture(marked.line, Some(WHO));
    assert!(!allowed(gesture));
}
