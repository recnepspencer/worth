//! A merge that would meet conflicts is refused exactly as the same merge
//! without them: the source's protection first, actor or not, then the
//! merge gate in its own order, so whether a conflict waits never changes
//! which refusal a principal is told (S8).

use worth_authz::{Ability, BranchProtection, Error as AuthzError, GrantTarget};
use worth_id::{BranchId, EntityId};
use worth_relational::{BranchPolicyDecl, Error, Home, MergeOptions, Sharing, MAIN};
use worth_value::Value;

use super::fixture::{principal, SCOPE};
use super::governed::{as_principal, fork, grant, home, item, schema, ALICE, NAME, POLICY};

const FEATURE: BranchId = BranchId::new(1);

/// A label on `MAIN` that `FEATURE` renames and, when `conflicting`,
/// `MAIN` renames too, differently; otherwise `MAIN` moves on beside it.
/// Alice merges into `MAIN`.
fn world(conflicting: bool) -> Home {
    let home = home(schema(BranchPolicyDecl::new(POLICY), None));
    let merger = [Ability::Enter, Ability::Commit, Ability::Merge];
    grant(&home, ALICE, &merger, GrantTarget::Branch(MAIN));
    grant(
        &home,
        ALICE,
        &[Ability::Enter],
        GrantTarget::Branch(FEATURE),
    );
    let rows = [Ability::Read, Ability::Write];
    grant(&home, ALICE, &rows, GrantTarget::Scope(SCOPE));
    let label = home.act(MAIN, |tx| item(tx, "label", 1)).unwrap().0;
    assert_eq!(fork(&home), FEATURE);
    rename(&home, FEATURE, label, "theirs");
    match conflicting {
        true => rename(&home, MAIN, label, "ours"),
        false => drop(home.act(MAIN, |tx| item(tx, "main", 2)).unwrap()),
    }
    home
}

fn rename(home: &Home, branch: BranchId, label: EntityId, name: &str) {
    home.act(branch, |tx| {
        tx.put(label, NAME, vec![Value::Text(name.into())])
    })
    .unwrap();
}

fn protect(home: &Home, branch: BranchId, protection: BranchProtection) {
    home.set_sharing(branch, Sharing::Shared(protection))
        .unwrap();
}

fn merge(home: &Home, options: &MergeOptions) -> Result<(), Error> {
    home.merge_branch(MAIN, FEATURE, options, None).map(drop)
}

#[test]
fn a_conflicted_merge_out_of_a_branch_forbidding_it_is_refused_as_that() {
    for conflicting in [true, false] {
        let home = world(conflicting);
        protect(
            &home,
            FEATURE,
            BranchProtection::open().forbid_merge_as_source(),
        );
        for options in [as_principal(ALICE), MergeOptions::default()] {
            let refused = merge(&home, &options);
            assert!(
                matches!(
                    &refused,
                    Err(Error::Authz(AuthzError::MergeAsSourceForbidden { branch }))
                        if *branch == FEATURE
                ),
                "conflicting {conflicting}: {refused:?}"
            );
        }
    }
}

#[test]
fn an_inactive_principal_is_refused_as_inactive_into_a_branch_forbidding_merges() {
    for conflicting in [true, false] {
        let home = world(conflicting);
        protect(&home, MAIN, BranchProtection::open().forbid_merge_into());
        home.act(MAIN, |tx| tx.set_principal(principal(ALICE), false))
            .unwrap();
        let refused = merge(&home, &as_principal(ALICE));
        assert!(
            matches!(
                &refused,
                Err(Error::Authz(AuthzError::PrincipalInactive { .. }))
            ),
            "conflicting {conflicting}: {refused:?}"
        );
    }
}
