//! Branch isolation flags: a protected control branch can neither leak into
//! another branch by merge nor be forked or deleted, an isolated target
//! admits no merge, and no right overrides a protection refusal.

use worth_authz::{
    Ability, Audience, BranchAuthorization, BranchOperation, BranchProtection, Decision,
    DenialReason, Error, GrantTarget, MergeRequest, RebacPolicy, RowRef,
};
use worth_id::BranchId;

use super::world::{at, principal, row, FactWorld, MAIN};

const CONTROL: BranchId = BranchId::new(7);

fn governance() -> BranchAuthorization {
    BranchAuthorization::all_from(RebacPolicy::new())
}

/// Alice holds every built-in right on main, the control branch and scope 1.
fn world() -> FactWorld {
    let mut world = FactWorld::new();
    for target in [
        GrantTarget::Branch(MAIN),
        GrantTarget::Branch(CONTROL),
        GrantTarget::Scope(row(1, 0).scope()),
    ] {
        world.allow(principal(1), &Ability::ALL, target);
    }
    world
}

fn merge_control_into_main(touched: &[RowRef]) -> MergeRequest<'_> {
    MergeRequest::new(Audience::new(principal(1), MAIN, at(0)), CONTROL, touched)
}

#[test]
fn a_control_branch_never_merges_into_another_branch() {
    let (world, touched) = (world(), [row(1, 1)]);
    let control = BranchProtection::open().forbid_merge_as_source();
    let gate = governance();
    assert_eq!(
        gate.merge_gate()
            .admit(
                &world,
                &merge_control_into_main(&touched).source_protected_by(control)
            )
            .err(),
        Some(Error::MergeAsSourceForbidden { branch: CONTROL }),
        "every right on both branches does not lift the protection"
    );
    assert!(
        gate.merge_gate()
            .admit(
                &world,
                &merge_control_into_main(&touched).protected_by(control)
            )
            .is_ok(),
        "the flag guards the branch as a source, not as a target"
    );
}

#[test]
fn an_isolated_target_admits_no_merge_into_it() {
    let (world, touched) = (world(), [row(1, 1)]);
    let isolated = BranchProtection::open().forbid_merge_into();
    let gate = governance();
    assert_eq!(
        gate.merge_gate()
            .admit(
                &world,
                &merge_control_into_main(&touched).protected_by(isolated)
            )
            .err(),
        Some(Error::MergeIntoForbidden { branch: MAIN })
    );
    assert!(gate
        .merge_gate()
        .admit(
            &world,
            &merge_control_into_main(&touched).source_protected_by(isolated)
        )
        .is_ok());
}

#[test]
fn a_protected_branch_cannot_be_forked_or_deleted_but_an_open_one_can() {
    let world = world();
    let alice = Audience::new(principal(1), CONTROL, at(0));
    let sealed = BranchProtection::open()
        .forbid_branch_from()
        .forbid_delete();
    let gate = governance();
    assert_eq!(
        gate.authorize_branch_from(&world, alice, sealed).err(),
        Some(Error::BranchFromForbidden { branch: CONTROL })
    );
    assert_eq!(
        gate.authorize_delete(&world, alice, sealed).err(),
        Some(Error::DeleteForbidden { branch: CONTROL })
    );
    let fork = gate
        .authorize_branch_from(&world, alice, BranchProtection::open())
        .expect("an open branch forks");
    assert_eq!(
        (fork.actor(), fork.branch(), fork.operation()),
        (principal(1), CONTROL, BranchOperation::BranchFrom)
    );
    let delete = gate
        .authorize_delete(&world, alice, BranchProtection::open())
        .expect("an open branch is deleted by a holder of delete");
    assert_eq!(delete.operation(), BranchOperation::Delete);
}

#[test]
fn forking_needs_fork_and_deleting_needs_delete_on_the_branch() {
    let mut world = FactWorld::new();
    let data = [Ability::Read, Ability::ReadSensitive, Ability::Write];
    world.allow(principal(2), &data, GrantTarget::Branch(MAIN));
    let bob = Audience::new(principal(2), MAIN, at(0));
    let open = BranchProtection::open();
    let missing = |ability| Error::MissingRight {
        principal: principal(2),
        ability,
        target: GrantTarget::Branch(MAIN),
    };
    assert_eq!(
        governance().authorize_branch_from(&world, bob, open).err(),
        Some(missing(Ability::Fork)),
        "data rights on the branch open no lifecycle operation"
    );
    world.allow(principal(2), &[Ability::Merge], GrantTarget::Branch(MAIN));
    assert_eq!(
        governance().authorize_delete(&world, bob, open).err(),
        Some(missing(Ability::Delete)),
        "merge does not stand in for delete"
    );
    world.allow(principal(2), &[Ability::Delete], GrantTarget::Branch(MAIN));
    let deleting = governance().authorize_delete(&world, bob, open);
    assert_eq!(
        deleting.map(|admitted| admitted.operation()),
        Ok(BranchOperation::Delete)
    );
}

#[test]
fn each_flag_refuses_exactly_its_operation_with_its_own_reason() {
    let flags = [
        (
            BranchProtection::open().forbid_direct_writes(),
            BranchOperation::DirectWrite,
            DenialReason::DirectWriteForbidden,
        ),
        (
            BranchProtection::open().forbid_delete(),
            BranchOperation::Delete,
            DenialReason::DeleteForbidden,
        ),
        (
            BranchProtection::open().forbid_merge_as_source(),
            BranchOperation::MergeAsSource,
            DenialReason::MergeAsSourceForbidden,
        ),
        (
            BranchProtection::open().forbid_merge_into(),
            BranchOperation::MergeInto,
            DenialReason::MergeIntoForbidden,
        ),
        (
            BranchProtection::open().forbid_branch_from(),
            BranchOperation::BranchFrom,
            DenialReason::BranchFromForbidden,
        ),
    ];
    for (protection, forbidden, reason) in flags {
        for (_, operation, _) in flags {
            let expected = if operation == forbidden {
                Decision::Denied(reason)
            } else {
                Decision::Allowed
            };
            assert_eq!(
                protection.decide(operation),
                expected,
                "{protection:?} {operation:?}"
            );
        }
    }
    let shared = BranchProtection::open().share_workspace();
    assert!(shared.shares_workspace() && !BranchProtection::open().shares_workspace());
    for (_, operation, _) in flags {
        assert_eq!(
            shared.decide(operation),
            Decision::Allowed,
            "sharing decides nothing"
        );
    }
    let all = BranchProtection::open()
        .forbid_delete()
        .forbid_merge_as_source()
        .forbid_merge_into()
        .forbid_branch_from();
    assert!(all.forbids_delete() && all.forbids_merge_as_source());
    assert!(all.forbids_merge_into() && all.forbids_branch_from());
    assert!(!all.forbids_direct_writes() && !all.requires_distinct_approver());
}
