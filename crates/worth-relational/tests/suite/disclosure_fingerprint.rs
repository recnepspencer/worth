//! A view's disclosure fingerprint names every home row an authorization
//! decision reads — principals, memberships, grants and branch
//! protections — and no other home row: a memo entry, a tag or a global
//! record leaves it alone, so a memo entry stays reusable across them.

use worth_authz::{Ability, BranchProtection, Grant, GrantTarget, Rights};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{no_note, DisclosureFingerprint, DurabilityPolicy, Home, Sharing, MAIN};
use worth_value::Value;

use super::fixture::{home, principal, text, SCOPE};

fn entity(table: u32, slot: u64) -> EntityId {
    EntityId::new(TableId::new(table), slot, 0)
}

#[test]
fn the_disclosure_fingerprint_moves_with_authority_rows_and_no_other_home_row() {
    let home = home();
    // Every change lands on MAIN or the home, never on `quiet`, so the
    // head a view of `quiet` selects stays put and only home rows remain
    // to move its fingerprint.
    let quiet = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    let viewer = principal(1);
    let fingerprint = |home: &Home| -> DisclosureFingerprint {
        home.view(quiet, viewer, None)
            .unwrap()
            .disclosure_fingerprint()
            .unwrap()
    };
    let (member, group) = (principal(2), principal(3));
    let changes: [(&str, bool, Box<dyn Fn(&Home)>); 7] = [
        (
            "a principal's status",
            true,
            Box::new(|home| {
                home.act(MAIN, |tx| tx.set_principal(member, true)).unwrap();
            }),
        ),
        (
            "a group membership",
            true,
            Box::new(|home| {
                home.act(MAIN, |tx| tx.add_member(member, group)).unwrap();
            }),
        ),
        (
            "a grant",
            true,
            Box::new(|home| {
                let rights = Rights::of(&[Ability::Read]);
                let grant = Grant::allow(entity(91, 1), member, rights, GrantTarget::Scope(SCOPE));
                home.act(MAIN, |tx| tx.grant(&grant)).unwrap();
            }),
        ),
        (
            "a branch protection",
            true,
            Box::new(|home| {
                let protection = BranchProtection::open().forbid_delete();
                home.set_sharing(MAIN, Sharing::Shared(protection)).unwrap();
            }),
        ),
        (
            "a memo entry",
            false,
            Box::new(|home| {
                let fields = Some(vec![Value::Int(1)]);
                home.memo_put(entity(70, 1), SchemaAspectId::new(1), fields)
                    .unwrap();
            }),
        ),
        (
            "a tag",
            false,
            Box::new(|home| {
                let head = home.branch(MAIN).unwrap().head();
                home.tag_frontier_expected(entity(50, 1), None, head)
                    .unwrap();
            }),
        ),
        (
            "a global record",
            false,
            Box::new(|home| {
                home.act(MAIN, |tx| tx.put_record(entity(60, 1), vec![text("r")]))
                    .unwrap();
            }),
        ),
    ];
    for (what, decides, change) in changes {
        let before = fingerprint(&home);
        change(&home);
        assert_eq!(
            fingerprint(&home) != before,
            decides,
            "writing {what} moves the fingerprint exactly when it decides disclosure"
        );
    }
}
