//! Branch lifecycle rights and data rights are separate families: any
//! right granted on a branch decides only what one may do to the branch,
//! never which of its rows one may read or write, and a grant bound to a
//! purpose discloses only to a reader reading for it.

use worth_authz::{Ability, Grant, GrantTarget, PurposeId, Rights};
use worth_id::{EntityId, TableId};
use worth_relational::{Reader, MAIN};
use worth_value::Value;

use super::fixture::{home, labelled, lifecycle, principal, text, LABEL, SCOPE};

const HOLDER: u64 = 80;
const AUDIT: PurposeId = PurposeId::new(7);

fn grant(home: &worth_relational::Home, slot: u64, grant: impl FnOnce(EntityId) -> Grant) {
    home.act(MAIN, |tx| {
        tx.set_principal(principal(HOLDER), true)?;
        tx.grant(&grant(EntityId::new(TableId::new(96), slot, 0)))
    })
    .unwrap();
}

#[test]
fn every_right_on_a_branch_still_reads_and_writes_none_of_its_rows() {
    let home = home();
    let row = labelled(&home, "confidential", 1);
    let all = Rights::of(&[Ability::Read, Ability::Write, Ability::ReadSensitive])
        .union(Rights::BRANCH_LIFECYCLE);
    grant(&home, 1, |id| {
        Grant::allow(id, principal(HOLDER), all, GrantTarget::Branch(MAIN))
    });
    let view = home.view(MAIN, principal(HOLDER), None).unwrap();
    assert!(view.get(row, LABEL).unwrap().is_none());
    assert!(!view.exists(row).unwrap());
    let mut tx = home.begin(MAIN, Some(principal(HOLDER))).unwrap();
    tx.put(row, LABEL, vec![text("overwritten"), Value::Int(2)])
        .unwrap();
    let outcome = home.commit(tx, None);
    assert!(!outcome.is_committed(), "{outcome:?}");

    grant(&home, 2, |id| {
        let rights = Rights::of(&[Ability::Read, Ability::Write]);
        Grant::allow(id, principal(HOLDER), rights, GrantTarget::Scope(SCOPE))
    });
    let mut tx = home.begin(MAIN, Some(principal(HOLDER))).unwrap();
    tx.put(row, LABEL, vec![text("edited"), Value::Int(2)])
        .unwrap();
    assert!(home.commit(tx, None).is_committed(), "row rights admit it");
}

#[test]
fn writing_a_granted_row_needs_commit_on_the_branch() {
    let home = home();
    let row = labelled(&home, "draft", 1);
    grant(&home, 1, |id| {
        let rights = Rights::of(&[Ability::Read, Ability::Write]);
        Grant::allow(id, principal(HOLDER), rights, GrantTarget::Scope(SCOPE))
    });
    let edit = |home: &worth_relational::Home| {
        let mut tx = home.begin(MAIN, Some(principal(HOLDER))).unwrap();
        tx.put(row, LABEL, vec![text("edited"), Value::Int(2)])
            .unwrap();
        home.commit(tx, None).is_committed()
    };
    assert!(!edit(&home), "no commit right on the branch");
    home.act(MAIN, |tx| lifecycle(tx, principal(HOLDER), MAIN))
        .unwrap();
    assert!(edit(&home));
}

#[test]
fn a_purpose_bound_grant_discloses_only_while_reading_for_its_purpose() {
    let home = home();
    let row = labelled(&home, "ledger", 1);
    grant(&home, 1, |id| {
        let rights = Rights::of(&[Ability::Read]);
        Grant::allow(id, principal(HOLDER), rights, GrantTarget::Scope(SCOPE)).for_purpose(AUDIT)
    });
    let reader = |purpose| Reader::new(principal(HOLDER)).for_purpose(purpose);
    let sees = |purpose| {
        let view = home.view(MAIN, reader(purpose), None).unwrap();
        view.get(row, LABEL).unwrap().is_some()
    };
    assert!(sees(Some(AUDIT)));
    assert!(!sees(None));
    assert!(!sees(Some(PurposeId::new(8))));
    let posture = |purpose| home.posture(MAIN, reader(purpose)).unwrap();
    assert_ne!(posture(Some(AUDIT)), posture(None));
    assert_eq!(
        home.view(MAIN, reader(Some(AUDIT)), None)
            .unwrap()
            .posture()
            .unwrap(),
        posture(Some(AUDIT)),
        "a view's posture is its reader's, purpose included"
    );
}
