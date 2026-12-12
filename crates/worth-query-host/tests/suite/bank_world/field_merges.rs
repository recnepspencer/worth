//! Two tellers edit one account on two branches and the merge decides
//! field by field, each by its declared law: a balance by both deltas,
//! tags member by member, a note by the richer side, a label by its later
//! logical write. A field only one side touched is never in question, and
//! a conflict resolved on one field leaves its siblings' clean edits.

use std::collections::BTreeSet;

use worth_query_decl::{BoundedString, Counter, EntityRef};
use worth_query_host::{
    AspectMerge, ChooseField, ConflictKind, MergeDecision, Resolutions, Session, Side, MAIN,
};

use super::super::fixture::text;
use super::program::{
    act, diverge, home, member, merge, open_account, open_hub, Account, Bank, Teller, NORTH, TELLER,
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
    act::<Teller, _>(teller, |w| w.set(north, Account::LABEL, text(label))).unwrap();
}

#[test]
fn concurrent_counter_set_and_richer_edits_land_without_a_conflict() {
    let (_home, teller, north) = opened();
    let (fork, review) = diverge(
        &teller,
        |w| {
            w.add(north, Account::BALANCE, 30)?;
            w.set(north, Account::TAGS, tags(&["retail", "vip"]))?;
            w.set(north, Account::NOTE, Some(text("audited")))
        },
        |w| {
            w.add(north, Account::BALANCE, -20)?;
            w.set(north, Account::TAGS, tags(&["payroll"]))?;
            w.clear(north, Account::NOTE)
        },
    );
    assert!(review.conflicts().is_empty(), "{:?}", review.conflicts());
    assert!(review.field_conflicts().is_empty());
    // A landed row names its field, so a counter reads as the balance.
    let landed = review.landed_values().expect("nothing conflicts");
    let balance = landed.iter().find(|row| row.field == "balance").unwrap();
    assert_eq!((balance.entity, balance.row), (north.id(), "bank.account"));
    merge(&teller, fork, &Resolutions::new());
    let merged = teller.pin().unwrap().view(north).unwrap();
    assert_eq!(merged.balance, Counter::new(110));
    // The tag main removed stays removed; both sides' adds stay.
    assert_eq!(merged.tags, tags(&["payroll", "vip"]));
    let pin = teller.pin().unwrap();
    let tags_revision = &pin.why_changed(north, Account::TAGS, 1).unwrap()[0];
    assert_eq!(tags_revision.after.as_ref(), Some(&merged.tags));
    assert_eq!(
        tags_revision.merge_decision,
        Some(MergeDecision::AutoLaw(AspectMerge::AdditiveSet))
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
        let review = teller.branches().preview_merge(fork, &Resolutions::new());
        assert!(review.unwrap().conflicts().is_empty());
        merge(&teller, fork, &Resolutions::new());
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
        |w| w.set(north, Account::CREDIT_LIMIT, 300),
        |w| {
            w.set(north, Account::CREDIT_LIMIT, 800)?;
            w.set(north, Account::LABEL, text("North Main"))
        },
    );
    let conflicts = review.field_conflicts();
    assert_eq!(conflicts.len(), 1, "{conflicts:?}");
    let conflict = conflicts[0];
    assert_eq!(
        (conflict.entity, conflict.row),
        (north.id(), "bank.account")
    );
    assert_eq!(conflict.field, "credit_limit");
    let mut resolutions = Resolutions::new();
    resolutions.choose_field(north, Account::CREDIT_LIMIT, Side::Source);
    merge(&teller, fork, &resolutions);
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
    act::<Teller, _>(&teller, |w| w.set(north, Account::NOTE, Some(text("old")))).unwrap();
    let (fork, review) = diverge(
        &teller,
        |w| w.clear(north, Account::NOTE),
        |w| w.set(north, Account::LABEL, text("North Main")),
    );
    assert!(review.conflicts().is_empty(), "{:?}", review.conflicts());
    merge(&teller, fork, &Resolutions::new());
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
    for (side, kept) in [(Side::Target, true), (Side::Source, false)] {
        let (_home, teller, north) = opened();
        let (fork, review) = diverge(
            &teller,
            |w| w.delete(north),
            |w| w.set(north, Account::LABEL, text("North Main")),
        );
        let kinds: Vec<ConflictKind> = review.conflicts().iter().map(|c| c.kind()).collect();
        assert!(kinds.contains(&ConflictKind::ModifyDelete), "{kinds:?}");
        let mut resolutions = Resolutions::new();
        for conflict in review.conflicts() {
            resolutions.choose(conflict, side);
        }
        merge(&teller, fork, &resolutions);
        let pin = teller.pin().unwrap();
        assert_eq!(pin.exists(north).unwrap(), kept, "{side:?}");
        if kept {
            let account = pin.view(north).unwrap();
            assert_eq!(account.label, text("North Main"));
            assert_eq!(account.balance, Counter::new(100));
        }
    }
}

#[test]
fn undo_merge_refuses_a_newer_equal_label_without_losing_a_sibling_edit_or_taking_the_name() {
    for sibling in [true, false] {
        let (home, teller, north) = opened();
        let (fork, _) = diverge(
            &teller,
            |w| {
                w.set(north, Account::LABEL, text("11"))?;
                if sibling {
                    w.set(north, Account::NOTE, Some(text("approved")))?;
                }
                Ok(())
            },
            |w| w.add(north, Account::BALANCE, 1),
        );
        let b = teller.branches();
        let merged = b
            .merge_branch(fork, &Resolutions::new(), None, None)
            .unwrap()
            .commit()
            .unwrap();
        relabel(&teller, north, "12");
        relabel(&teller, north, "11");
        // The merge law sees the newer write before any fork, so the
        // refusal touches nothing on disk.
        let before = home.media_counters();
        assert!(b.prepare_undo_merge(merged, "rollback").is_err());
        let written = home.media_counters().since(&before);
        assert_eq!((written.writes, written.syncs()), (0, 0), "{written:?}");
        assert!(b.lookup("rollback").is_err());
        b.create("rollback").unwrap();
    }
}

#[test]
fn undo_merge_never_keeps_a_counter_while_reverting_its_sibling_field() {
    let (_home, teller, north) = opened();
    let (fork, _) = diverge(
        &teller,
        |w| {
            w.add(north, Account::BALANCE, 5)?;
            w.set(north, Account::NOTE, Some(text("approved")))
        },
        |w| w.set(north, Account::LABEL, text("east")),
    );
    let b = teller.branches();
    let merged = b
        .merge_branch(fork, &Resolutions::new(), None, None)
        .unwrap()
        .commit()
        .unwrap();
    let after = teller.pin().unwrap().view(north).unwrap();
    // Two reverts withdraw the increment twice. New edits then restore
    // both values, leaving the field equal to the merge result.
    b.revert_commit(merged).unwrap();
    b.revert_commit(merged).unwrap();
    let low = teller.pin().unwrap().view(north).unwrap().balance;
    act::<Teller, _>(&teller, |w| {
        w.add(north, Account::BALANCE, after.balance.total() - low.total())?;
        w.set(north, Account::NOTE, Some(text("approved")))
    })
    .unwrap();
    let restored = teller.pin().unwrap().view(north).unwrap();
    assert_eq!(
        (restored.balance, restored.note),
        (after.balance, after.note)
    );
    assert!(b.prepare_undo_merge(merged, "rollback").is_err());
    assert!(b.lookup("rollback").is_err());
}
