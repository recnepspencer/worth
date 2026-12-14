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

/// What [`WHO`], or the system, is answered for a line from `from` said to
/// continue `parent`, having checked that a refusal lands nothing.
fn continued(home: &Home, by: Option<EntityId>, from: BranchId, parent: BranchId) -> Error {
    let note = ForkNote::HistoryLine {
        parent,
        forked_at: None,
    };
    refused(home, by, from, note)
}

#[track_caller]
fn refused(home: &Home, by: Option<EntityId>, from: BranchId, note: ForkNote) -> Error {
    let before = home.last_lsn();
    let answer = home.fork(from, history(by), note).unwrap_err();
    assert_eq!(home.last_lsn(), before, "a refused fork lands nothing");
    answer
}

fn lacks_commit(branch: BranchId) -> Error {
    Error::Authz(worth_authz::Error::MissingRight {
        principal: WHO,
        ability: Ability::Commit,
        target: GrantTarget::Branch(branch),
    })
}

/// The right to one line opens none from another: naming a parent does not
/// make a branch part of its history.
#[test]
fn commit_on_one_line_opens_no_line_of_another_branch() {
    let marked = Marked::new(&[]);
    let (home, line, pin) = (&marked.home, marked.line, marked.pin);
    let mine = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    allow(home, mine, &[Ability::Commit]);
    let closed = BranchProtection::open()
        .forbid_branch_from()
        .forbid_direct_writes()
        .forbid_delete();
    home.set_sharing(line, Sharing::Shared(closed), None)
        .unwrap();
    for theirs in [line, pin] {
        let answer = continued(home, Some(WHO), theirs, mine);
        assert_eq!(answer, lacks_commit(theirs));
        let answer = continued(home, None, theirs, mine);
        assert!(matches!(answer, Error::Schema(_)), "{answer:?}");
    }
}

/// Without the right to a line, the refusal is the same whether or not the
/// branch asked about is its pin.
#[test]
fn a_refused_line_does_not_say_whose_pin_a_branch_is() {
    let marked = Marked::new(&[]);
    for from in [marked.pin, MAIN] {
        let answer = continued(&marked.home, Some(WHO), from, marked.line);
        assert_eq!(answer, lacks_commit(marked.line));
    }
}

/// A pin's history is the line's it was taken on, so naming the pin itself
/// does not let commit on the pin stand in for commit there.
#[test]
fn a_line_from_a_pin_continues_the_line_it_was_taken_on() {
    let marked = Marked::new(&[Ability::Commit]);
    allow(&marked.home, marked.line, &[]);
    let answer = continued(&marked.home, Some(WHO), marked.pin, marked.pin);
    assert!(matches!(answer, Error::Schema(_)), "{answer:?}");
}

/// A bookmark of a pin would belong to the pin, so commit kept there would
/// open lines of a history whose own line has withdrawn it.
#[test]
fn a_pin_takes_no_bookmark_of_its_own() {
    let pinned = |pin| Error::BranchPinned(pin);
    let asked: [(&[Ability], _, fn(BranchId) -> Error); 3] = [
        (&[Ability::Commit], Some(WHO), pinned),
        (&[], None, pinned),
        (&[], Some(WHO), lacks_commit),
    ];
    for (inherited, by, expected) in asked {
        let marked = Marked::new(inherited);
        allow(&marked.home, marked.line, &[]);
        let another = ForkNote::Bookmark("another".into());
        let answer = refused(&marked.home, by, marked.pin, another);
        assert_eq!(answer, expected(marked.pin));
    }
}

/// A history fork needs no fork right, so it cannot make an ordinary
/// branch: one with a name, or one no record says is history.
#[test]
fn commit_without_fork_opens_no_ordinary_branch() {
    let marked = Marked::new(&[]);
    allow(&marked.home, marked.line, &[Ability::Commit]);
    for note in [ForkNote::Name("named".into()), ForkNote::None] {
        let answer = refused(&marked.home, Some(WHO), marked.line, note);
        assert!(matches!(answer, Error::Schema(_)), "{answer:?}");
    }
}
