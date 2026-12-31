//! Each side of a row change names the row's class owner exactly as that
//! side's disclosed projection shows it: a merge's preview, the committed
//! pins either side of it and the live stream across it all agree, and a
//! row that only became visible answers as one newly born, never telling
//! that it already existed out of sight.

use worth_query_decl::{Ability, EntityId, EntityRef};
use worth_query_host::{
    BranchId, ChangeKind, ConflictReview, Frame, GrantTarget, Home, RowChange, Session, Side, MAIN,
};
use worth_query_ops::ClassOwner;
use worth_query_ops::{OpsReadExt, OpsSessionExt};

use super::super::fixture::{grant, text};
use super::program::{
    act_teller, decimal, member, open_account, open_hub, Account, Bank, BankOp, Opened, SubAccount,
    NORTH, SOUTH, TELLER,
};

/// A principal reading the north partition and the hub only, who may
/// preview merges into `main`.
pub(super) fn north_reader(home: &Home<Bank>) -> Session<Bank> {
    let who = home
        .govern(|tx| tx.set_principal(b"north", true))
        .unwrap()
        .0;
    let read = &[Ability::Read];
    grant(home, ("north@10", who), read, GrantTarget::Scope(NORTH));
    grant(
        home,
        ("north@12", who),
        read,
        GrantTarget::Scope(super::program::HUB),
    );
    let merge = &[Ability::Read, Ability::Merge];
    grant(home, ("north@main", who), merge, GrantTarget::Branch(MAIN));
    home.session(who).unwrap()
}

pub(super) fn child(teller: &Session<Bank>, parent: EntityRef<Account>) -> EntityRef<SubAccount> {
    act_teller(
        teller,
        [BankOp::InsertSubAccount {
            parent,
            principal: decimal("1000"),
        }],
    )
    .unwrap()
    .subs[0]
}

/// The three accounts of a world: one born on the fork, one that crosses
/// from the hidden south partition into the north, and the hub.
struct Rows {
    born: Opened,
    born_child: EntityRef<SubAccount>,
    crossing: Opened,
    crossing_child: EntityRef<SubAccount>,
}

/// The choices landing what `fork` did: `credit_limit` merges manually,
/// so each account born or closed there awaits a lifecycle choice.
fn source_wins(teller: &Session<Bank>, fork: BranchId) -> ConflictReview<Bank> {
    let review = teller
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    let mut choices = review.clone_merge().unwrap();
    for conflict in review
        .conflicts()
        .iter()
        .filter(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
    {
        choices.resolve(conflict, Side::Source).unwrap();
    }
    choices
}

/// What `reader` is shown across one merge of `fork`: the preview's
/// landing, the committed pins' diff, and the live frame. A merge that
/// moves a co-disclosure edge resets the stream, as any such commit does.
struct Shown {
    landed: Vec<RowChange>,
    committed: Vec<RowChange>,
    live: Frame<u64, Vec<RowChange>>,
}

fn shown(teller: &Session<Bank>, reader: &Session<Bank>, fork: BranchId) -> Shown {
    let choices = source_wins(teller, fork);
    let mut preview = source_wins(reader, fork);
    preview.refresh().unwrap();
    let before = reader.pin().unwrap();
    let landed = preview.with_candidate(|p| p.diff_from(&before)).unwrap();
    let mut stream = reader.changes().unwrap();
    super::program::merge(teller, fork, Some(&choices));
    let committed = reader.pin().unwrap().diff_from(&before).unwrap();
    let live = stream.poll().unwrap();
    assert_eq!(owners(&landed), owners(&committed));
    Shown {
        landed,
        committed,
        live,
    }
}

fn owners(changes: &[RowChange]) -> Vec<(EntityId, Option<ClassOwner>, Option<ClassOwner>)> {
    (changes.iter())
        .map(|c| (c.entity, c.before_owner, c.after_owner))
        .collect()
}

fn find(changes: &[RowChange], id: EntityId) -> &RowChange {
    changes.iter().find(|change| change.entity == id).unwrap()
}

/// A world whose crossing account sits hidden in the south on `main`
/// before the fork when `hidden`, and is born straight into the north on
/// the fork otherwise. `main` moves too, out of the reader's sight, so the
/// merge is three-way.
fn world(hidden: bool) -> (Session<Bank>, Session<Bank>, BranchId, Rows) {
    let home = super::program::home();
    let teller = member(&home, "teller", TELLER);
    let reader = north_reader(&home);
    let hub = open_hub(&teller);
    let south = open_account(&teller, SOUTH, hub, "sid").account;
    let early = hidden.then(|| {
        let opened = open_account(&teller, SOUTH, hub, "cy");
        (child(&teller, opened.account), opened)
    });
    let fork = teller.branches().create("fork").unwrap();
    teller.branches().switch(fork).unwrap();
    let (crossing_child, crossing) = match early {
        Some((child, opened)) => {
            act_teller(
                &teller,
                [
                    BankOp::MoveCustomerScope {
                        customer: opened.customer,
                        scope: NORTH,
                    },
                    BankOp::MoveAccountScope {
                        account: opened.account,
                        scope: NORTH,
                    },
                ],
            )
            .unwrap();
            (child, opened)
        }
        None => {
            let opened = open_account(&teller, NORTH, hub, "cy");
            (child(&teller, opened.account), opened)
        }
    };
    let born = open_account(&teller, NORTH, hub, "bo");
    let born_child = child(&teller, born.account);
    teller.branches().switch(MAIN).unwrap();
    act_teller(
        &teller,
        [BankOp::SetAccountLabel {
            account: south,
            label: text("sid2"),
        }],
    )
    .unwrap();
    let rows = Rows {
        born,
        born_child,
        crossing,
        crossing_child,
    };
    (teller, reader, fork, rows)
}

#[test]
fn merge_preview_pins_and_live_name_the_same_owner_on_each_side() {
    let home = super::program::home();
    let teller = member(&home, "teller", TELLER);
    let reader = north_reader(&home);
    let hub = open_hub(&teller);
    let kept = open_account(&teller, NORTH, hub, "ada").account;
    let kept_child = child(&teller, kept);
    let doomed = open_account(&teller, NORTH, hub, "bea").account;
    let fork = teller.branches().create("fork").unwrap();
    teller.branches().switch(fork).unwrap();
    act_teller(
        &teller,
        [
            BankOp::SetSubAccountPrincipal {
                sub: kept_child,
                principal: decimal("25"),
            },
            BankOp::SetHubCode {
                hub,
                code: text("CHY"),
            },
            BankOp::DeleteAccount { account: doomed },
        ],
    )
    .unwrap();
    let born = open_account(&teller, NORTH, hub, "cy");
    teller.branches().switch(MAIN).unwrap();
    let Shown {
        landed,
        committed,
        live,
    } = shown(&teller, &reader, fork);
    // No co-disclosure edge moved, so the stream tells the same delta.
    assert_eq!(live, Frame::Delta(committed.clone()));
    let (root, owned) = (ClassOwner::Root, ClassOwner::OwnedBy);
    let unclassed = Some(ClassOwner::Unclassed);
    let cases = [
        (
            kept_child.id(),
            Some(owned(kept.id())),
            Some(owned(kept.id())),
        ),
        (hub.id(), unclassed, unclassed),
        (doomed.id(), Some(root(doomed.id())), None),
        (born.account.id(), None, Some(root(born.account.id()))),
        (born.customer.id(), None, unclassed),
    ];
    for changes in [&landed, &committed] {
        for (id, before, after) in cases {
            let change = find(changes, id);
            assert_eq!((change.before_owner, change.after_owner), (before, after));
        }
        assert!(matches!(
            find(changes, hub.id()).kind,
            ChangeKind::Updated { .. }
        ));
        assert_eq!(find(changes, doomed.id()).kind, ChangeKind::Removed);
    }
}

#[test]
fn rows_born_or_crossing_into_sight_have_no_owner_before() {
    let (teller, reader, fork, rows) = world(true);
    let Shown {
        landed, committed, ..
    } = shown(&teller, &reader, fork);
    let Rows { born, crossing, .. } = &rows;
    let cases = [
        (born.account.id(), ClassOwner::Root(born.account.id())),
        (born.customer.id(), ClassOwner::Unclassed),
        (rows.born_child.id(), ClassOwner::OwnedBy(born.account.id())),
        (
            crossing.account.id(),
            ClassOwner::Root(crossing.account.id()),
        ),
        (crossing.customer.id(), ClassOwner::Unclassed),
        (
            rows.crossing_child.id(),
            ClassOwner::OwnedBy(crossing.account.id()),
        ),
    ];
    for changes in [&landed, &committed] {
        assert_eq!(changes.len(), cases.len(), "{changes:?}");
        for (id, after) in cases {
            let change = find(changes, id);
            assert_eq!(change.kind, ChangeKind::Inserted);
            assert_eq!(
                (change.before_owner, change.after_owner),
                (None, Some(after))
            );
        }
    }
}

/// A row's owners and kind with entity ids replaced by the row's place in
/// the world, so two worlds compare whatever ids they drew.
fn shape(rows: &Rows, changes: &[RowChange]) -> Vec<String> {
    let names = [
        (rows.born.account.id(), "born"),
        (rows.born.customer.id(), "born customer"),
        (rows.born_child.id(), "born child"),
        (rows.crossing.account.id(), "crossing"),
        (rows.crossing.customer.id(), "crossing customer"),
        (rows.crossing_child.id(), "crossing child"),
    ];
    let name = |id| {
        (names.iter())
            .find(|(of, _)| *of == id)
            .map_or("?", |(_, n)| *n)
    };
    let owner = |owner: Option<ClassOwner>| match owner {
        Some(ClassOwner::Root(id)) => format!("root {}", name(id)),
        Some(ClassOwner::OwnedBy(id)) => format!("owned by {}", name(id)),
        other => format!("{other:?}"),
    };
    let mut shaped: Vec<String> = (changes.iter())
        .map(|c| {
            let (before, after) = (owner(c.before_owner), owner(c.after_owner));
            format!(
                "{} {}: {:?} {before} -> {after}",
                name(c.entity),
                c.row,
                c.kind
            )
        })
        .collect();
    shaped.sort();
    shaped
}

#[test]
fn a_row_hidden_before_answers_exactly_as_a_row_absent_before() {
    let twins = [true, false].map(|hidden| {
        let (teller, reader, fork, rows) = world(hidden);
        let shown = shown(&teller, &reader, fork);
        let live = match shown.live {
            Frame::Delta(changes) => Frame::Delta(shape(&rows, &changes)),
            Frame::Reset(missed) => Frame::Reset(missed),
            other @ (Frame::Pending { .. } | Frame::Quiet) => {
                panic!("the merge moves rows the reader sees: {other:?}")
            }
        };
        let landed = shape(&rows, &shown.landed);
        assert!(landed.iter().all(|row| !row.contains('?')), "{landed:?}");
        (landed, shape(&rows, &shown.committed), live)
    });
    assert_eq!(twins[0], twins[1]);
}
