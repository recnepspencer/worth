//! The replay authority Lean model's conformance vectors, replayed against
//! production. Each movement takes one row between partitions, for an actor
//! holding every right on one partition and each standing on the other.
//! Where something is withheld from the actor, the cell runs in two homes
//! that differ only there, and the two must answer and look alike.

use worth_authz::{Ability, DisclosedRow, Error as AuthzError, Grant, GrantTarget, Rights};
use worth_home::{Home, MergeOptions, Receipt, ReplayActor, ReplayAs};
use worth_id::{BranchId, CommitId, EntityId, ScopeKey, TableId};
use worth_relational::{Error, Tx, MAIN};
use worth_value::Value;

use super::field_merge_vectors::lean_vector;
use super::fixture::{home, on, principal, text, NODE, NOTE, OWNS, SCOPE};
use super::governed::{fork, grant};

mod passages;

const LEAN: &str = include_str!("../../../../proofs/lean/HostSoundness/ReplayAuthority.lean");
/// The partition the actor's standing is about.
const SEALED: ScopeKey = ScopeKey::__from_raw_storage(2);
const ACTOR: u64 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Movement {
    Pick,
    Revert,
    Reapply,
    Undo,
    Redo,
}

/// Every movement, as the model's `movements` orders them.
const MOVEMENTS: [Movement; 5] = [
    Movement::Pick,
    Movement::Revert,
    Movement::Reapply,
    Movement::Undo,
    Movement::Redo,
];

/// Where the commit found the row and where it left it, as the model's
/// `placements` orders them.
const PLACEMENTS: [[ScopeKey; 2]; 4] = [
    [SCOPE, SCOPE],
    [SCOPE, SEALED],
    [SEALED, SCOPE],
    [SEALED, SEALED],
];

/// Whether the actor enters the branch the commit is read from, and what it
/// holds on the sealed partition.
#[derive(Clone, Copy, Debug)]
struct Standing {
    enters: bool,
    sealed: &'static [Ability],
}

const fn entered(sealed: &'static [Ability]) -> Standing {
    Standing {
        enters: true,
        sealed,
    }
}

/// Every standing, as the model's `actors` orders them.
const STANDINGS: [Standing; 5] = [
    Standing {
        enters: false,
        sealed: &[Ability::Read, Ability::Write],
    },
    entered(&[]),
    entered(&[Ability::Read]),
    entered(&[Ability::Write]),
    entered(&[Ability::Read, Ability::Write]),
];

/// What the sealed partition holds on each side of the commit.
#[derive(Clone, Copy, Debug)]
struct Sealed {
    before: &'static str,
    after: &'static str,
    /// The target changed the sealed row since, so a pick of it conflicts.
    diverged: bool,
}

const PLAIN: Sealed = Sealed {
    before: "before",
    after: "after",
    diverged: false,
};

/// The sealed partition as it may equally stand for an actor answered `code`,
/// or nothing when the actor was shown all of it.
fn twin(movement: Movement, standing: Standing, code: u64) -> Option<Sealed> {
    if !standing.sealed.contains(&Ability::Read) {
        return Some(Sealed {
            before: "altered before",
            after: "altered after",
            diverged: true,
        });
    }
    // Refused entry, the actor still reads the target: what differs is the
    // side only the source's history holds.
    match (code, movement) {
        (1, Movement::Revert) => Some(Sealed {
            before: "altered before",
            ..PLAIN
        }),
        (1, _) => Some(Sealed {
            after: "altered after",
            ..PLAIN
        }),
        _ => None,
    }
}

/// What the row holds in a partition, where `open` is what the open one has.
fn held(scope: ScopeKey, open: &str, sealed: &str) -> Vec<Value> {
    vec![text(if scope == SEALED { sealed } else { open })]
}

fn landed(home: &Home, act: impl FnOnce(&mut Tx) -> Result<(), Error>) -> CommitId {
    home.act(MAIN, act).unwrap().1.commit().expect("a commit")
}

/// A home standing where its movement starts.
struct Stage {
    home: Home,
    row: EntityId,
    source: BranchId,
    commit: CommitId,
}

fn staged(movement: Movement, [before, after]: [ScopeKey; 2], sealed: Sealed) -> Stage {
    let home = home();
    let mut row = None;
    landed(&home, |tx| {
        let created = tx.create(NODE, 0, before)?;
        row = Some(created);
        tx.put(created, NOTE, held(before, "before", sealed.before))
    });
    let row = row.expect("a row");
    let change = |tx: &mut Tx| {
        if before != after {
            tx.move_scope(row, after)?;
        }
        tx.put(row, NOTE, held(after, "after", sealed.after))
    };
    let (source, commit) = match movement {
        Movement::Pick => {
            let source = fork(&home);
            let picked = home.act(source, change).unwrap().1.commit();
            if sealed.diverged && before == SEALED {
                landed(&home, |tx| tx.put(row, NOTE, vec![text("diverged")]));
            }
            (source, picked.expect("a commit"))
        }
        Movement::Revert => {
            let made = landed(&home, change);
            (fork(&home), made)
        }
        Movement::Reapply => {
            let side = fork(&home);
            home.act(side, change).unwrap();
            on(&home, MAIN, "beside");
            let merged = home.merge_branch(MAIN, side, &MergeOptions::default(), None);
            let merged = merged.unwrap().commit().expect("a merge");
            let source = fork(&home);
            home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
            (source, merged)
        }
        Movement::Undo | Movement::Redo => {
            let made = landed(&home, change);
            if movement == Movement::Redo {
                home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
            }
            (MAIN, made)
        }
    };
    Stage {
        home,
        row,
        source,
        commit,
    }
}

fn admitted(stage: &Stage, standing: Standing) {
    let home = &stage.home;
    let every = [Ability::Enter, Ability::Commit];
    let entry: &[Ability] = match standing.enters {
        true => &every,
        false => &[Ability::Commit],
    };
    if stage.source != MAIN {
        grant(home, ACTOR, &every, GrantTarget::Branch(MAIN));
    }
    grant(home, ACTOR, entry, GrantTarget::Branch(stage.source));
    let rows = [Ability::Read, Ability::Write];
    grant(home, ACTOR, &rows, GrantTarget::Scope(SCOPE));
    grant(home, ACTOR, standing.sealed, GrantTarget::Scope(SEALED));
}

fn moved(movement: Movement, stage: &Stage) -> Result<Receipt, Error> {
    let actor = principal(ACTOR);
    let (home, commit) = (&stage.home, stage.commit);
    let by = ReplayActor::Principal(ReplayAs {
        actor: actor.into(),
        source: stage.source,
    });
    match movement {
        Movement::Pick => home.cherry_pick(MAIN, commit, by, None),
        Movement::Revert => home.revert_commit(MAIN, commit, by, None),
        Movement::Reapply => home.reapply_undone_merge(MAIN, commit, by, None),
        Movement::Undo => home.undo(&home.expected_head(MAIN).unwrap(), Some(actor)),
        Movement::Redo => home
            .expected_head(MAIN)
            .and_then(|head| home.redo(&head, &head, Some(actor.into()))),
    }
}

/// The model's code for what the movement answered.
fn code(source: BranchId, outcome: &Result<Receipt, Error>) -> u64 {
    match outcome {
        Ok(_) => 0,
        Err(Error::Authz(AuthzError::MissingRight {
            ability: Ability::Enter,
            target: GrantTarget::Branch(on),
            ..
        })) if *on == source => 1,
        Err(Error::Authz(AuthzError::RowsOutOfReach {
            ability: Ability::Read,
            branch,
            ..
        })) if *branch == source => 4,
        Err(Error::Authz(AuthzError::RowsOutOfReach {
            ability: Ability::Write,
            branch: MAIN,
            ..
        })) => 7,
        Err(Error::UnknownCommit(_)) => 2,
        Err(other) => panic!("no movement answers {other:?}"),
    }
}

/// What the actor learns: the answer, and the row as its own view has it.
#[derive(Debug, PartialEq)]
struct Learned {
    code: u64,
    row: Option<DisclosedRow>,
}

fn tried(movement: Movement, places: [ScopeKey; 2], standing: Standing, sealed: Sealed) -> Learned {
    let stage = staged(movement, places, sealed);
    admitted(&stage, standing);
    let standing_row = |home: &Home| {
        let mut tx = home.begin(MAIN, None).unwrap();
        (
            tx.scope_of(stage.row).unwrap(),
            tx.get(stage.row, NOTE).unwrap(),
        )
    };
    let home = &stage.home;
    let before = (home.branch(MAIN).unwrap().head(), standing_row(home));
    let outcome = moved(movement, &stage);
    let code = code(stage.source, &outcome);
    if code == 0 {
        let backward = matches!(movement, Movement::Revert | Movement::Undo);
        let (scope, open, sealed) = match backward {
            true => (places[0], "before", sealed.before),
            false => (places[1], "after", sealed.after),
        };
        let carried = (Some(scope), Some(held(scope, open, sealed)));
        assert_eq!(standing_row(home), carried);
    } else {
        let after = (home.branch(MAIN).unwrap().head(), standing_row(home));
        assert_eq!(after, before, "a refused movement lands nothing");
    }
    let row = home.view(MAIN, principal(ACTOR), None).ok();
    let row = row.and_then(|view| view.get(stage.row, NOTE).unwrap());
    Learned { code, row }
}

#[test]
fn every_movement_asks_of_its_actor_what_the_lean_model_says() {
    let mut expected = lean_vector(LEAN, "authorityVector").into_iter();
    for movement in MOVEMENTS {
        for places in PLACEMENTS {
            for standing in STANDINGS {
                let cell = (movement, places, standing);
                let learned = tried(movement, places, standing, PLAIN);
                assert_eq!(Some(learned.code), expected.next(), "{cell:?}");
                if let Some(altered) = twin(movement, standing, learned.code) {
                    let twin = tried(movement, places, standing, altered);
                    assert_eq!(twin, learned, "{cell:?}");
                }
            }
        }
    }
    assert_eq!(expected.next(), None, "every cell was replayed");
}

/// Picks an edit of a sealed row its source opened to the actor through an
/// owner the actor reads, or not, when the edit was made and at its head.
fn inherited(opened: bool, opens: bool) -> u64 {
    let home = home();
    let mut rows = None;
    landed(&home, |tx| {
        let (owner, row) = (tx.create(NODE, 0, SEALED)?, tx.create(NODE, 0, SEALED)?);
        rows = Some((owner, row));
        tx.put(row, NOTE, vec![text("before")])
    });
    let (owner, row) = rows.expect("two rows");
    let source = fork(&home);
    let owned = |owned: bool| {
        home.act(source, |tx| match owned {
            true => tx.relate(OWNS, row, owner),
            false => tx.unrelate(OWNS, row, owner),
        })
        .unwrap();
    };
    if opened {
        owned(true);
    }
    let edited = home.act(source, |tx| tx.put(row, NOTE, vec![text("after")]));
    let commit = edited.unwrap().1.commit().expect("a commit");
    if opened != opens {
        owned(opens);
    }
    let stage = Stage {
        home,
        row,
        source,
        commit,
    };
    admitted(&stage, entered(&[Ability::Write]));
    let id = EntityId::new(TableId::new(93), 0, 0);
    let (read, owner) = (Rights::of(&[Ability::Read]), GrantTarget::Entity(owner));
    let reads = Grant::allow(id, principal(ACTOR), read, owner);
    stage.home.act(MAIN, |tx| tx.grant(&reads)).unwrap();
    code(source, &moved(Movement::Pick, &stage))
}

#[test]
fn a_replay_reads_by_what_its_source_relates_now() {
    let answers = [(false, false), (false, true), (true, false), (true, true)]
        .map(|(opened, opens)| inherited(opened, opens));
    assert_eq!(answers.to_vec(), lean_vector(LEAN, "inheritedVector"));
}

#[test]
fn only_a_commit_its_source_holds_is_replayed_and_only_after_entry() {
    let mut answers = Vec::new();
    for enters in [false, true] {
        let mut stage = staged(Movement::Pick, [SCOPE, SCOPE], PLAIN);
        let elsewhere = fork(&stage.home);
        let edit = |tx: &mut Tx| tx.put(stage.row, NOTE, vec![text("elsewhere")]);
        let foreign = stage.home.act(elsewhere, edit).unwrap().1.commit();
        let sealed = &[Ability::Read, Ability::Write];
        admitted(&stage, Standing { enters, sealed });
        let ids = [
            stage.commit,
            foreign.unwrap(),
            CommitId::from_bytes([7; 32]),
        ];
        // The refused ones first, so each is asked of the same home.
        let mut codes = ids.map(|_| 0);
        for (id, answer) in ids.into_iter().zip(&mut codes).rev() {
            stage.commit = id;
            *answer = code(stage.source, &moved(Movement::Pick, &stage));
        }
        answers.extend(codes);
    }
    assert_eq!(answers, lean_vector(LEAN, "lookupVector"));
}
