//! Two tellers edit one account on two branches and the merge decides
//! field by field, each by its declared law: a balance by both deltas,
//! tags member by member, a note by the richer side, a label by its later
//! logical write. A field only one side touched is never in question, and
//! a conflict resolved on one field leaves its siblings' clean edits.

use std::collections::BTreeSet;
use worth_query_ops::MergeDecision;
use worth_query_ops::PinnedSnapshotOpsExt;

use worth_query_decl::{lowering::MergeLaw, BoundedString, Counter, EntityRef};
use worth_query_host::{Session, Side, SnapshotRead, MAIN};

use super::super::fixture::text;
use super::program::{
    act_teller, diverge, home, member, merge, open_account, open_hub, Account, Bank, BankOp, NORTH,
    TELLER,
};

fn tags(names: &[&str]) -> BTreeSet<BoundedString<16>> {
    names.iter().map(|name| text(name)).collect()
}

/// A teller and the north account, opened on `main`.
fn opened() -> (
    worth_query_host::Home<Bank>,
    Session<Bank>,
    EntityRef<Account>,
) {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let north = open_account(&teller, NORTH, hub, "north").account;
    (home, teller, north)
}

fn relabel(teller: &Session<Bank>, north: EntityRef<Account>, label: &str) {
    act_teller(
        teller,
        [BankOp::SetAccountLabel {
            account: north,
            label: text(label),
        }],
    )
    .unwrap();
}

#[test]
fn concurrent_counter_set_and_richer_edits_land_without_a_conflict() {
    let (_home, teller, north) = opened();
    let (fork, review) = diverge(
        &teller,
        [
            BankOp::AddAccountBalance {
                account: north,
                delta: 30,
            },
            BankOp::SetAccountTags {
                account: north,
                tags: tags(&["retail", "vip"]),
            },
            BankOp::SetAccountNote {
                account: north,
                note: Some(text("audited")),
            },
        ],
        [
            BankOp::AddAccountBalance {
                account: north,
                delta: -20,
            },
            BankOp::SetAccountTags {
                account: north,
                tags: tags(&["payroll"]),
            },
            BankOp::SetAccountNote {
                account: north,
                note: None,
            },
        ],
    );
    assert!(review.conflicts().is_empty(), "{:?}", review.conflicts());
    assert!(review
        .conflicts()
        .iter()
        .all(|c| !matches!(c, worth_query_host::Conflict::Field { .. })));
    let after_balance = review
        .with_candidate(|p| Ok(p.view(north)?.balance))
        .expect("nothing conflicts");
    assert_eq!(after_balance, Counter::new(110));
    merge(&teller, fork, None);
    let merged = teller.pin().unwrap().view(north).unwrap();
    assert_eq!(merged.balance, Counter::new(110));
    // The tag main removed stays removed; both sides' adds stay.
    assert_eq!(merged.tags, tags(&["payroll", "vip"]));
    let pin = teller.pin().unwrap();
    let tags_revision = &pin.why_changed(north, Account::TAGS, 1).unwrap()[0];
    assert_eq!(tags_revision.after.as_ref(), Some(&merged.tags));
    assert_eq!(
        tags_revision.merge_decision,
        Some(MergeDecision::AutoLaw(MergeLaw::AdditiveSet))
    );
    // A value beats a concurrent clear.
    assert_eq!(merged.note, Some(text("audited")));
}

#[test]
fn a_label_keeps_its_later_logical_write_from_either_side() {
    for fork_writes_last in [true, false] {
        let (_home, teller, north) = opened();
        let fork = teller.branches().create("fork").unwrap();
        let (later, earlier) = match fork_writes_last {
            true => (fork, MAIN),
            false => (MAIN, fork),
        };
        teller.branches().switch(earlier).unwrap();
        relabel(&teller, north, "earlier");
        teller.branches().switch(later).unwrap();
        relabel(&teller, north, "first");
        relabel(&teller, north, "later");
        teller.branches().switch(MAIN).unwrap();
        let review = teller
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(fork));
        assert!(review.unwrap().conflicts().is_empty());
        merge(&teller, fork, None);
        let merged = teller.pin().unwrap().view(north).unwrap();
        assert_eq!(
            merged.label,
            text("later"),
            "fork wrote last: {fork_writes_last}"
        );
    }
}

#[test]
fn resolving_the_credit_limit_by_its_source_keeps_the_targets_label_edit() {
    let (_home, teller, north) = opened();
    let (fork, review) = diverge(
        &teller,
        [BankOp::SetAccountCreditLimit {
            account: north,
            credit_limit: 300,
        }],
        [
            BankOp::SetAccountCreditLimit {
                account: north,
                credit_limit: 800,
            },
            BankOp::SetAccountLabel {
                account: north,
                label: text("North Main"),
            },
        ],
    );
    let conflicts = review.conflicts();
    assert_eq!(conflicts.len(), 1, "{conflicts:?}");
    let conflict = &conflicts[0];
    let worth_query_host::Conflict::Field {
        entity, row, field, ..
    } = *conflict
    else {
        panic!("expected field conflict: {conflict:?}");
    };
    assert_eq!((entity, row), (north.id(), "bank.account"));
    assert_eq!(field, "credit_limit");
    let mut resolutions = review.clone_merge().unwrap();
    let mut other = teller
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    assert!(other.resolve(conflict, Side::Source).is_err());
    assert_eq!(
        {
            let mut _r = resolutions.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        }
        .digest()
        .unwrap(),
        review.digest().unwrap()
    );
    resolutions.resolve(conflict, Side::Source).unwrap();
    merge(&teller, fork, Some(&resolutions));
    let merged = teller.pin().unwrap().view(north).unwrap();
    assert_eq!(merged.credit_limit, 300);
    assert_eq!(
        teller
            .pin()
            .unwrap()
            .why_merged(north, Account::CREDIT_LIMIT)
            .unwrap()
            .unwrap()
            .decision,
        MergeDecision::ManualResolution
    );
    assert_eq!(merged.label, text("North Main"));
}

#[test]
fn a_cleared_note_stays_cleared_beside_a_sibling_edit() {
    let (_home, teller, north) = opened();
    act_teller(
        &teller,
        [BankOp::SetAccountNote {
            account: north,
            note: Some(text("old")),
        }],
    )
    .unwrap();
    let (fork, review) = diverge(
        &teller,
        [BankOp::SetAccountNote {
            account: north,
            note: None,
        }],
        [BankOp::SetAccountLabel {
            account: north,
            label: text("North Main"),
        }],
    );
    assert!(review.conflicts().is_empty(), "{:?}", review.conflicts());
    merge(&teller, fork, None);
    let merged = teller.pin().unwrap().view(north).unwrap();
    assert_eq!(merged.note, None);
    let cleared = &teller
        .pin()
        .unwrap()
        .why_changed(north, Account::NOTE, 1)
        .unwrap()[0];
    assert_eq!(cleared.after, None);
    assert_eq!(cleared.merge_decision, Some(MergeDecision::TookSource));
    assert_eq!(merged.label, text("North Main"));
}

#[test]
fn an_edit_against_a_delete_resolves_toward_either_side() {
    for (choice, kept) in [(Side::Target, true), (Side::Source, false)] {
        let (_home, teller, north) = opened();
        let (fork, review) = diverge(
            &teller,
            [BankOp::DeleteAccount { account: north }],
            [BankOp::SetAccountLabel {
                account: north,
                label: text("North Main"),
            }],
        );
        assert!(
            review
                .conflicts()
                .iter()
                .any(|c| matches!(c, worth_query_host::Conflict::Delete { .. })),
            "{:?}",
            review.conflicts()
        );
        let mut resolutions = review.clone_merge().unwrap();
        assert_eq!(
            review
                .conflicts()
                .iter()
                .filter(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
                .count(),
            1
        );
        resolutions
            .resolve(
                review
                    .conflicts()
                    .iter()
                    .find(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
                    .unwrap(),
                choice,
            )
            .unwrap();
        merge(&teller, fork, Some(&resolutions));
        let pin = teller.pin().unwrap();
        assert_eq!(pin.exists(north).unwrap(), kept, "{choice:?}");
        if kept {
            let account = pin.view(north).unwrap();
            assert_eq!(account.label, text("North Main"));
            assert_eq!(account.balance, Counter::new(100));
        }
    }
}

#[test]
fn restoring_an_account_requires_its_customer_and_preserves_its_hub() {
    for remove_customer in [false, true] {
        let (_home, teller, north) = opened();
        let prior = teller.pin().unwrap().view(north).unwrap();
        let mut ours = vec![BankOp::DeleteAccount { account: north }];
        if remove_customer {
            ours.push(BankOp::DeleteCustomer {
                customer: prior.owner,
            });
        }
        let (fork, review) = diverge(
            &teller,
            [
                BankOp::SetAccountLabel {
                    account: north,
                    label: text("restored"),
                },
                BankOp::SetAccountRegion {
                    account: north,
                    region: text("west"),
                },
            ],
            ours,
        );
        let mut choices = review.clone_merge().unwrap();
        assert_eq!(
            review
                .conflicts()
                .iter()
                .filter(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
                .count(),
            1
        );
        choices
            .resolve(
                review
                    .conflicts()
                    .iter()
                    .find(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
                    .unwrap(),
                Side::Source,
            )
            .unwrap();
        if remove_customer {
            let before = teller.pin().unwrap().commit();
            assert!(teller
                .branches()
                .ref_transaction()
                .unwrap()
                .land(choices.clone_merge().unwrap(), None)
                .is_err());
            assert_eq!(teller.pin().unwrap().commit(), before);
            assert!(!teller.pin().unwrap().exists(north).unwrap());
        } else {
            merge(&teller, fork, Some(&choices));
            let row = teller.pin().unwrap().view(north).unwrap();
            assert_eq!(
                (row.owner, row.clearing_hub),
                (prior.owner, prior.clearing_hub)
            );
            assert_eq!((row.label, row.region), (text("restored"), text("west")));
        }
    }
}
