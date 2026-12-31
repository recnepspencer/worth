//! A field withheld from a reader never tells it whether the field is set
//! (S8): a clerk who may not read social security numbers nor reveal PINs
//! observes an account whose number is first written (and its unique key
//! first derived), or whose PIN is first sealed, exactly as its twin whose
//! number and PIN never are: on the change stream, in a commit diff, in a
//! merge preview's landed values and in the account's stamp. A commit that
//! writes only such fields, setting or clearing them, wakes no clerk.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use worth_query_ops::{OpsReadExt, OpsSessionExt};

use worth_query_decl::{Ability, EntityRef};
use worth_query_host::{ChangeKind, Frame, SnapshotRead, Stamp, MAIN};
use worth_query_ops::Changes;

use super::super::fixture::text;
use super::program::{
    act_teller, home, member, open_account, open_hub, Account, BankOp, NORTH, TELLER,
};

/// What a clerk may do: read and preview merges, never sensitive fields.
const CLERK: &[Ability] = &[Ability::Read, Ability::Merge];

/// Everything the clerk observes of the edit.
#[derive(Debug, Eq, PartialEq)]
struct Observed {
    streamed: Vec<(&'static str, ChangeKind)>,
    diffed: Vec<(&'static str, ChangeKind)>,
    landed: String,
    stamp: Stamp,
}

/// What a commit writes that the clerk may not observe.
#[derive(Clone, Copy)]
enum Hidden {
    Nothing,
    Number,
    Pin,
    /// The number, cleared once set.
    Cleared,
}

/// Returns the operation writing `hidden` to `north`, if any.
fn write_op(north: EntityRef<Account>, hidden: Hidden) -> Option<BankOp> {
    match hidden {
        Hidden::Nothing => None,
        Hidden::Number => Some(BankOp::SetAccountSsn {
            account: north,
            ssn: Some(text("078-05-1120")),
        }),
        Hidden::Pin => Some(BankOp::SealAccountPin {
            account: north,
            pin: text("1234"),
            master_key_byte: 9,
        }),
        Hidden::Cleared => Some(BankOp::SetAccountSsn {
            account: north,
            ssn: None,
        }),
    }
}

/// The clerk's observations of a relabel on a fork, merged into main,
/// with an inherited PIN or a newly written number.
fn observed(hidden: Hidden) -> Observed {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let clerk = member(&home, "clerk", CLERK);
    let north: EntityRef<Account> =
        open_account(&teller, NORTH, open_hub(&teller), "north").account;
    let mut init_ops = vec![BankOp::SetAccountLabel {
        account: north,
        label: text("before"),
    }];
    if matches!(hidden, Hidden::Pin)
        && let Some(op) = write_op(north, hidden)
    {
        init_ops.push(op);
    }
    act_teller(&teller, init_ops).unwrap();
    let mut stream = clerk.changes().unwrap();
    stream.poll().unwrap();
    let from = clerk.pin().unwrap().commit();
    let fork = teller.branches().create("fork").unwrap();
    teller.branches().switch(fork).unwrap();
    let mut fork_ops = vec![BankOp::SetAccountLabel {
        account: north,
        label: text("renamed"),
    }];
    if !matches!(hidden, Hidden::Pin)
        && let Some(op) = write_op(north, hidden)
    {
        fork_ops.push(op);
    }
    act_teller(&teller, fork_ops).unwrap();
    teller.branches().switch(MAIN).unwrap();
    let clerk_before = clerk.pin().unwrap();
    let review = clerk
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(fork));
    let landed = format!(
        "{:?}",
        review
            .unwrap()
            .with_candidate(|p| p.diff_from(&clerk_before))
            .unwrap()
    );
    let branches = teller.branches();
    let digest = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap()
        .digest()
        .unwrap();
    branches.merge_branch(fork, Some(digest), None).unwrap();
    let rows = |changes: &[worth_query_host::RowChange]| {
        (changes.iter())
            .map(|change| (change.row, change.kind.clone()))
            .collect()
    };
    let Frame::Delta(streamed) = stream.poll().unwrap() else {
        panic!("the relabel is a change");
    };
    let to = clerk.pin().unwrap().commit();
    Observed {
        streamed: rows(&streamed),
        diffed: rows(
            &(clerk
                .pin_at(worth_query_host::PinTarget::Commit(to))
                .unwrap())
            .diff_from(
                &clerk
                    .pin_at(worth_query_host::PinTarget::Commit(from))
                    .unwrap(),
            )
            .unwrap(),
        ),
        landed,
        stamp: clerk.pin().unwrap().stamp(north).unwrap().unwrap(),
    }
}

#[test]
fn a_clerk_cannot_tell_a_first_written_number_from_none() {
    let written = observed(Hidden::Number);
    assert_eq!(written, observed(Hidden::Nothing));
    let relabelled = ChangeKind::Updated {
        fields: vec![Account::LABEL.id()],
    };
    assert_eq!(written.streamed, vec![("bank.account", relabelled)]);
}

#[test]
fn a_clerk_cannot_observe_an_inherited_pin() {
    assert_eq!(observed(Hidden::Pin), observed(Hidden::Nothing));
}

#[test]
fn a_preview_cannot_seal_a_pin() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let north = open_account(&teller, NORTH, open_hub(&teller), "north").account;
    let branch = worth_query_ops::OpsHome::new(&home)
        .fork_environment(&teller, "preview")
        .unwrap();
    teller.branches().switch(branch).unwrap();
    assert!(act_teller(
        &teller,
        write_op(north, Hidden::Pin).into_iter().collect::<Vec<_>>()
    )
    .is_err());
}

/// A change stream and the count of its wakes.
fn counted(stream: &Changes) -> Arc<AtomicUsize> {
    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    (stream.on_dirty(move || {
        seen.fetch_add(1, Ordering::SeqCst);
    }))
    .unwrap();
    count
}

#[test]
fn a_commit_writing_only_withheld_fields_wakes_no_clerk() {
    for hidden in [Hidden::Number, Hidden::Pin, Hidden::Cleared] {
        let home = home();
        let teller = member(&home, "teller", TELLER);
        let clerk = member(&home, "clerk", CLERK);
        let north = open_account(&teller, NORTH, open_hub(&teller), "north").account;
        if let Hidden::Cleared = hidden {
            act_teller(
                &teller,
                write_op(north, Hidden::Number)
                    .into_iter()
                    .collect::<Vec<_>>(),
            )
            .unwrap();
        }
        let (mut watching, mut told) = (clerk.changes().unwrap(), teller.changes().unwrap());
        let (woken, informed) = (counted(&watching), counted(&told));
        act_teller(
            &teller,
            write_op(north, hidden).into_iter().collect::<Vec<_>>(),
        )
        .unwrap();
        assert_eq!(woken.load(Ordering::SeqCst), 0, "the clerk is not woken");
        assert!(matches!(watching.poll().unwrap(), Frame::Quiet));
        assert!(informed.load(Ordering::SeqCst) > 0, "the teller is woken");
        assert!(matches!(told.poll().unwrap(), Frame::Delta(_)));
    }
}
