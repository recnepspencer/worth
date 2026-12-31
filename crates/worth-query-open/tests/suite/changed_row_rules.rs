//! A pin fits every board it is posted on. Check edits from either side,
//! including detachments and moves, through the same declared program.

use std::cell::Cell;
use std::collections::BTreeSet;

use worth_query_decl::lowering::{
    LinkChange, RuleChanges, RuleDecl, Watch, WorthEntity, WorthRule,
};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, ProgramDecl, RebacPolicy, ScopeKey, Violation,
    WorthAction, WorthEntity,
};
use worth_query_host::{Acted, Error, GrantTarget, Run, Session, SnapshotRead, MAIN};
use worth_query_open::{RamDisk, RamMedia};

use super::fixture::{config, grant, principal, refused_by, Doc, FiledIn, Folder, OWNER, SCOPE};

#[derive(WorthEntity)]
#[worth(name = "board.board")]
pub struct Board {
    pub limit: i64,
}

#[derive(WorthEntity)]
#[worth(name = "board.pin")]
pub struct Pin {
    pub size: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "board.posted", from = Pin, to = Board, on_delete = detach, cross_context)]
pub struct Posted;

#[derive(WorthAction)]
#[worth(name = "board.edit", writes(Board, Pin, Posted, Doc))]
pub struct Edit {}

const RULE: &str = "board.fits";
const LARGE: &str = "pin exceeds board limit";
const OTHER: ScopeKey = ScopeKey::__from_raw_storage(1);

pub struct Fits;

impl ::worth_query_decl::__macro::WorthDeclaration for Fits {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthRule for Fits {
    const RULE: RuleDecl = RuleDecl::changes(
        RULE,
        &[
            Watch::rows::<Board>(),
            Watch::rows::<Pin>(),
            Watch::links::<Posted>(),
        ],
        &[Board::ENTITY, Pin::ENTITY],
        fits,
    );
}

fn fits(changes: &RuleChanges<'_>) -> Result<(), Violation> {
    let boards = changes.changed::<Board>()?;
    let pins = changes.changed::<Pin>()?;
    let links = changes.links::<Posted>()?;
    assert!(!boards.is_empty() || !pins.is_empty() || !links.is_empty());
    let mut check = changes.seeds::<Pin>()?;
    let targets = changes.seeds::<Board>()?;
    for link in &links {
        assert!(check.contains(&link.from) && targets.contains(&link.to));
        assert_eq!(
            changes.targets::<Posted>(link.from)?.contains(&link.to),
            link.change == LinkChange::Added
        );
        assert_eq!(
            changes.sources::<Posted>(link.to)?.contains(&link.from),
            link.change == LinkChange::Added
        );
    }
    for board in &boards {
        check.extend(changes.sources::<Posted>(board.id)?);
    }
    check_images(changes, &boards, &pins, &links)?;
    for id in check {
        if let Some(pin) = changes.candidate(id)? {
            for board in changes.targets::<Posted>(id)? {
                if pin.size > changes.candidate(board)?.unwrap().limit {
                    return Err(Violation::new(LARGE));
                }
            }
        }
    }
    Ok(())
}

fn check_images(
    changes: &RuleChanges<'_>,
    boards: &[worth_query_decl::lowering::Delta<Board>],
    pins: &[worth_query_decl::lowering::Delta<Pin>],
    links: &[worth_query_decl::lowering::LinkDelta<Posted>],
) -> Result<(), Violation> {
    for pin in pins {
        assert_eq!(
            changes.candidate(pin.id)?.map(|p| p.size),
            pin.after.as_ref().map(|p| p.size)
        );
        if pin.before_scope == Some(OTHER) && pin.after_scope == Some(SCOPE) {
            return Err(Violation::new("cannot move a pin back"));
        }
        if pin.before.as_ref().is_some_and(|p| p.size == 5) && pin.after.is_none() {
            assert_eq!((pin.before_scope, pin.after_scope), (Some(OTHER), None));
            let [link] = links else {
                panic!("deletion must detach the posted pin")
            };
            assert_eq!((link.from, link.change), (pin.id, LinkChange::Removed));
            return Err(Violation::new("protected pin"));
        }
    }
    if let ([board], [pin], [link]) = (boards, pins, links) {
        assert_eq!((link.from, link.to), (pin.id, board.id));
        assert_eq!(changes.seeds::<Pin>()?, BTreeSet::from([pin.id]));
        assert_eq!(changes.seeds::<Board>()?, BTreeSet::from([board.id]));
        let limits = (
            board.before.as_ref().map(|b| b.limit),
            board.after.as_ref().map(|b| b.limit),
        );
        let sizes = (
            pin.before.as_ref().map(|p| p.size),
            pin.after.as_ref().map(|p| p.size),
        );
        match link.change {
            LinkChange::Added => {
                assert_eq!((limits, sizes), ((None, Some(10)), (None, Some(3))));
                assert_eq!((board.before_scope, board.after_scope), (None, Some(SCOPE)));
                assert_eq!((pin.before_scope, pin.after_scope), (None, Some(SCOPE)));
            }
            LinkChange::Removed => {
                assert_eq!((limits, sizes), ((Some(10), Some(4)), (Some(3), Some(5))));
                assert_eq!(
                    (pin.before_scope, pin.after_scope),
                    (Some(SCOPE), Some(OTHER))
                );
                return Err(Violation::new("cannot detach during resize"));
            }
        }
    }
    Ok(())
}

/// Attempts even a discarded undeclared read when a document is inserted.
pub struct Access;

impl ::worth_query_decl::__macro::WorthDeclaration for Access {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthRule for Access {
    const RULE: RuleDecl =
        RuleDecl::changes("board.access", &[Watch::rows::<Doc>()], &[], |changes| {
            for doc in changes.changed::<Doc>()? {
                match doc.after.unwrap().size {
                    0 => {
                        drop(changes.changed::<Board>());
                    }
                    1 => {
                        drop(changes.candidate(doc.id));
                    }
                    2 => {
                        drop(changes.links::<FiledIn>());
                    }
                    3 => {
                        drop(changes.targets::<FiledIn>(doc.id));
                    }
                    _ => {}
                }
            }
            Ok(())
        });
}

worth_program! {
    pub struct Boards;
    name: "board.program",




    declare: [Fits, Access, Board, Pin, Doc, Folder, Edit, Posted, FiledIn],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Writer = Session<Boards>;
type Draft<'a> = worth_query_host::Draft<'a, Boards, Edit>;

fn edit<R>(
    session: &Writer,
    mut write: impl FnMut(&mut Draft<'_>) -> Result<R, Error>,
) -> Result<R, Error> {
    session
        .act(Run::fresh(session.principal(), Edit {}), |draft, _| {
            write(draft)
        })
        .and_then(Acted::executed)
        .map(|(value, _)| value)
}

fn posted() -> (Writer, Writer, EntityRef<Pin>, EntityRef<Board>) {
    let home =
        worth_query_open::HomeBuilder::<Boards>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "writer", OWNER);
    grant(&home, ("other", who), OWNER, GrantTarget::Scope(OTHER));
    let writer = home.session(who).unwrap();
    let (pin, board) = edit(&writer, |w| {
        let board = w.insert(Board { limit: 10 })?;
        let pin = w.insert(Pin { size: 3 })?;
        w.relate::<Posted>(pin, board)?;
        Ok((pin, board))
    })
    .unwrap();
    (writer, home.session(who).unwrap(), pin, board)
}

#[test]
fn a_combined_resize_move_and_detach_has_two_images_and_refuses_atomically() {
    let (writer, _, pin, board) = posted();
    let head = writer.pin().unwrap().commit();
    refused_by(
        edit(&writer, |w| {
            w.set(board, Board::LIMIT, 4)?;
            w.set(pin, Pin::SIZE, 6)?;
            w.set(pin, Pin::SIZE, 5)?;
            w.move_scope(pin, OTHER)?;
            w.unrelate::<Posted>(pin, board)
        }),
        RULE,
        "cannot detach during resize",
    );
    let snapshot = writer.pin().unwrap();
    assert_eq!(snapshot.commit(), head);
    assert_eq!(snapshot.row(pin).unwrap().size, 3);
    assert_eq!(snapshot.row(board).unwrap().limit, 10);
    refused_by(
        edit(&writer, |w| w.set(board, Board::LIMIT, 2)),
        RULE,
        LARGE,
    );
    edit(&writer, |w| w.move_scope(pin, OTHER)).unwrap();
    refused_by(
        edit(&writer, |w| w.move_scope(pin, SCOPE)),
        RULE,
        "cannot move a pin back",
    );
    edit(&writer, |w| w.set(pin, Pin::SIZE, 5)).unwrap();
    refused_by(edit(&writer, |w| w.delete(pin)), RULE, "protected pin");
    assert_eq!(writer.pin().unwrap().row(pin).unwrap().size, 5);
    edit(&writer, |w| w.set(pin, Pin::SIZE, 4)).unwrap();
    edit(&writer, |w| w.delete(pin)).unwrap();
    assert!(writer.pin().unwrap().row(pin).is_err());
}

#[test]
fn an_edge_alone_triggers_the_rule_and_repeated_writes_supply_only_the_net_edge() {
    let (writer, _, pin, board) = posted();
    edit(&writer, |w| w.unrelate::<Posted>(pin, board)).unwrap();
    edit(&writer, |w| w.set(pin, Pin::SIZE, 11)).unwrap();
    refused_by(
        edit(&writer, |w| {
            w.relate::<Posted>(pin, board)?;
            w.unrelate::<Posted>(pin, board)?;
            w.relate::<Posted>(pin, board)
        }),
        RULE,
        LARGE,
    );
    edit(&writer, |w| w.set(board, Board::LIMIT, 1)).unwrap();
}

#[test]
fn a_racing_limit_change_forces_a_fresh_decision_and_refuses_the_resize() {
    let (writer, second, pin, board) = posted();
    let attempts = Cell::new(0);
    let outcome = edit(&writer, |w| {
        attempts.set(attempts.get() + 1);
        if attempts.get() == 1 {
            edit(&second, |other| other.set(board, Board::LIMIT, 4)).unwrap();
        }
        w.set(pin, Pin::SIZE, 6)
    });
    refused_by(outcome, RULE, LARGE);
    assert_eq!(attempts.get(), 2);
    let snapshot = writer.pin().unwrap();
    assert_eq!(snapshot.row(pin).unwrap().size, 3);
    assert_eq!(snapshot.row(board).unwrap().limit, 4);
}

#[test]
fn a_merge_checks_the_result_against_the_target_board() {
    let (writer, _, pin, board) = posted();
    let branch = writer.branches().create("resize").unwrap();
    writer.branches().switch(branch).unwrap();
    edit(&writer, |w| w.set(pin, Pin::SIZE, 8)).unwrap();
    writer.branches().switch(MAIN).unwrap();
    edit(&writer, |w| w.set(board, Board::LIMIT, 6)).unwrap();
    let head = writer.pin().unwrap().commit();
    refused_by(
        writer.branches().merge_branch(branch, None, None).map(drop),
        RULE,
        LARGE,
    );
    assert_eq!(writer.pin().unwrap().commit(), head);
}

#[test]
fn undeclared_changes_candidates_and_adjacencies_fail_closed_even_when_discarded() {
    let (writer, ..) = posted();
    for size in 0..4 {
        assert!(matches!(
            edit(&writer, |w| w.insert(Doc { size })),
            Err(ref __e) if __e.invariant().map(|v| v.rule()) == Some("board.access")
        ));
    }
    edit(&writer, |w| w.insert(Doc { size: 4 })).unwrap();
}

#[test]
fn opening_refuses_an_unregistered_watch_or_candidate_table() {
    struct WatchMissing;
    impl ::worth_query_decl::__macro::WorthDeclaration for WatchMissing {
        type Kind = ::worth_query_decl::lowering::Rule;
        type Binding = ::worth_query_decl::__macro::ManualBound;
        const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
            ::worth_query_decl::__macro::ProgramEntry::Rule(
                ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
            );
    }
    impl WorthRule for WatchMissing {
        const RULE: RuleDecl = RuleDecl::changes(
            "board.unknown_link",
            &[Watch::links::<Posted>()],
            &[],
            |_| Ok(()),
        );
    }
    worth_program! {
        struct MissingLink;
        name: "board.no_links",

    declare: [WatchMissing, Board, Pin],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
    struct ReadMissing;
    impl ::worth_query_decl::__macro::WorthDeclaration for ReadMissing {
        type Kind = ::worth_query_decl::lowering::Rule;
        type Binding = ::worth_query_decl::__macro::ManualBound;
        const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
            ::worth_query_decl::__macro::ProgramEntry::Rule(
                ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
            );
    }
    impl WorthRule for ReadMissing {
        const RULE: RuleDecl = RuleDecl::changes(
            "board.unknown_row",
            &[Watch::rows::<Board>()],
            &[Pin::ENTITY],
            |_| Ok(()),
        );
    }
    worth_program! {
        struct MissingRow;
        name: "board.no_pins",

    declare: [ReadMissing, Board],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
    for (declaration, opened, missing, list) in [
        (
            ProgramDecl::of::<MissingLink>(),
            worth_query_open::HomeBuilder::<MissingLink>::new(
                RamMedia::new(&RamDisk::new()),
                config(),
            )
            .open()
            .map(drop),
            "board.posted",
            "relations",
        ),
        (
            ProgramDecl::of::<MissingRow>(),
            worth_query_open::HomeBuilder::<MissingRow>::new(
                RamMedia::new(&RamDisk::new()),
                config(),
            )
            .open()
            .map(drop),
            "board.pin",
            "entities",
        ),
    ] {
        let expected = declaration.unwrap_err();
        assert!(
            matches!(&expected, worth_query_decl::Error::Undeclared { missing: name, list: found, .. } if name == missing && *found == list)
        );
        assert!(
            matches!(opened.map_err(worth_query_runtime::error_into_inner), Err(worth_query_runtime::ErrorInner::Declaration(error)) if *error == expected)
        );
    }
}
