//! Branch governance: direct-write protection, merge rights on both branches
//! and every touched row, distinct approvers, and approvals that lapse.

use worth_authz::{
    Ability, Audience, BranchAuthorization, BranchProtection, Error, GrantTarget, Hop,
    MergeRequest, PathRule, RebacPolicy, RelationKind, RowRef, WriteRequest,
};
use worth_id::BranchId;

use super::world::{at, principal, row, FactWorld, MAIN};

const FEATURE: BranchId = BranchId::new(1);

fn governance() -> BranchAuthorization {
    BranchAuthorization::all_from(RebacPolicy::new())
}

/// Alice may enter the feature branch, and commit and merge on main; she
/// reads and writes scope 1 and only reads scope 2. Carol approves on main
/// until instant 50, reading scope 1 on both branches as an approver must.
fn world() -> FactWorld {
    let mut world = FactWorld::new();
    let (alice, carol) = (principal(1), principal(3));
    world.allow(alice, &[Ability::Enter], GrantTarget::Branch(FEATURE));
    world.allow(
        alice,
        &[Ability::Merge, Ability::Commit],
        GrantTarget::Branch(MAIN),
    );
    world.allow(
        alice,
        &[Ability::Read, Ability::Write],
        GrantTarget::Scope(row(1, 0).scope()),
    );
    world.allow(
        alice,
        &[Ability::Read],
        GrantTarget::Scope(row(2, 0).scope()),
    );
    let approval = worth_authz::Grant::allow(
        super::world::grant_id(900),
        carol,
        super::world::rights(&[Ability::Approve]),
        GrantTarget::Branch(MAIN),
    )
    .expiring_at(at(50));
    world.push(approval);
    world.allow(carol, &[Ability::Enter], GrantTarget::Branch(FEATURE));
    world.allow(
        carol,
        &[Ability::Read],
        GrantTarget::Scope(row(1, 0).scope()),
    );
    world
}

fn merge<'a>(who: u64, when: i64, touched: &'a [RowRef]) -> MergeRequest<'a> {
    MergeRequest::new(
        Audience::new(principal(who), MAIN, at(when)),
        FEATURE,
        touched,
    )
}

#[test]
fn a_protected_branch_refuses_direct_writes_but_admits_a_merge() {
    let (world, touched) = (world(), [row(1, 1), row(1, 2)]);
    let protection = BranchProtection::open().forbid_direct_writes();
    let alice = Audience::new(principal(1), MAIN, at(0));
    let write =
        governance().authorize_write(&world, &WriteRequest::new(alice, protection, &touched));
    assert_eq!(
        write.err(),
        Some(Error::DirectWriteForbidden { branch: MAIN })
    );
    let open = governance()
        .authorize_write(
            &world,
            &WriteRequest::new(alice, BranchProtection::open(), &touched),
        )
        .expect("an open branch admits the write");
    assert_eq!(
        (open.actor(), open.branch(), open.rows()),
        (principal(1), MAIN, 2)
    );
    let admitted = governance()
        .merge_gate()
        .admit(&world, &merge(1, 0, &touched).protected_by(protection))
        .expect("merging is how a protected branch changes");
    assert_eq!(
        (admitted.source(), admitted.target(), admitted.touched()),
        (FEATURE, MAIN, 2)
    );
}

#[test]
fn a_merge_needs_enter_on_the_source_and_merge_on_the_target() {
    let touched = [row(1, 1)];
    let mut world = world();
    let gate_world = world.clone();
    let source_read = gate_world
        .grants
        .iter()
        .find(|grant| grant.target() == GrantTarget::Branch(FEATURE))
        .copied()
        .expect("fixture grant");
    world.revoke(source_read);
    assert_eq!(
        governance()
            .merge_gate()
            .admit(&world, &merge(1, 0, &touched))
            .err(),
        Some(Error::MissingRight {
            principal: principal(1),
            ability: Ability::Enter,
            target: GrantTarget::Branch(FEATURE),
        })
    );
    let mut world = gate_world;
    world.deny(principal(1), &[Ability::Merge], GrantTarget::Branch(MAIN));
    assert_eq!(
        governance()
            .merge_gate()
            .admit(&world, &merge(1, 0, &touched))
            .err(),
        Some(Error::MissingRight {
            principal: principal(1),
            ability: Ability::Merge,
            target: GrantTarget::Branch(MAIN),
        })
    );
}

#[test]
fn a_merge_touching_rows_out_of_reach_is_refused_with_their_count() {
    let touched = [row(1, 1), row(2, 1), row(2, 2)];
    assert_eq!(
        governance()
            .merge_gate()
            .admit(&world(), &merge(1, 0, &touched))
            .err(),
        Some(Error::RowsOutOfReach {
            ability: Ability::Write,
            branch: MAIN,
            unreachable: 2
        }),
        "reading a scope at the source is not writing it at the target"
    );
    let mut world = world();
    world.allow(
        principal(1),
        &[Ability::Write],
        GrantTarget::Scope(row(2, 0).scope()),
    );
    assert!(governance()
        .merge_gate()
        .admit(&world, &merge(1, 0, &touched))
        .is_ok());
    world.deny(
        principal(1),
        &[Ability::Read],
        GrantTarget::Entity(row(2, 2).entity()),
    );
    assert_eq!(
        governance()
            .merge_gate()
            .admit(&world, &merge(1, 0, &touched))
            .err(),
        Some(Error::RowsOutOfReach {
            ability: Ability::Read,
            branch: FEATURE,
            unreachable: 1
        }),
        "a row hidden at the source cannot be merged even when writable"
    );
}

#[test]
fn a_distinct_approver_is_required_named_and_entitled() {
    let (world, touched) = (world(), [row(1, 1)]);
    let protected = |request: MergeRequest<'_>| {
        governance().merge_gate().admit(
            &world,
            &request.protected_by(BranchProtection::open().require_distinct_approver()),
        )
    };
    assert_eq!(
        protected(merge(1, 0, &touched)).err(),
        Some(Error::ApproverRequired { branch: MAIN })
    );
    assert_eq!(
        protected(merge(1, 0, &touched).approved_by(principal(1))).err(),
        Some(Error::ActorNotDistinct {
            principal: principal(1)
        })
    );
    assert_eq!(
        protected(merge(1, 0, &touched).approved_by(principal(2))).err(),
        Some(Error::MissingRight {
            principal: principal(2),
            ability: Ability::Approve,
            target: GrantTarget::Branch(MAIN),
        })
    );
    let admitted = protected(merge(1, 0, &touched).approved_by(principal(3))).expect("admitted");
    assert_eq!(admitted.approver(), Some(principal(3)));
    assert!(
        protected(merge(1, 50, &touched).approved_by(principal(3))).is_err(),
        "an approval grant that expired no longer stands"
    );
}

#[test]
fn a_suspended_actor_or_approver_is_refused_before_any_rights_check() {
    let touched = [row(1, 1)];
    let mut world = world();
    world.suspended.insert(principal(3));
    assert_eq!(
        governance()
            .merge_gate()
            .admit(&world, &merge(1, 0, &touched).approved_by(principal(3)))
            .err(),
        Some(Error::PrincipalInactive {
            principal: principal(3)
        })
    );
    world.suspended.insert(principal(1));
    assert_eq!(
        governance()
            .merge_gate()
            .admit(&world, &merge(1, 0, &touched))
            .err(),
        Some(Error::PrincipalInactive {
            principal: principal(1)
        })
    );
    let write = WriteRequest::new(
        Audience::new(principal(1), MAIN, at(0)),
        BranchProtection::open(),
        &touched,
    );
    assert_eq!(
        governance().authorize_write(&world, &write).err(),
        Some(Error::PrincipalInactive {
            principal: principal(1)
        })
    );
}

#[test]
fn a_merge_reads_its_rows_as_the_source_branch_holds_them() {
    // A deny reached through an edge only the source carries withholds the
    // row there, though the target has no such edge.
    let flagged = RelationKind::new(9);
    let policy = RebacPolicy::new()
        .path(PathRule::deny(super::world::rights(&[Ability::Read])).hop(Hop::out(flagged)));
    let gate = BranchAuthorization::all_from(policy);
    let (target, touched) = (world(), [row(1, 1)]);
    let mut source = target.clone();
    source.relate_through(row(1, 1).entity(), flagged, principal(1));
    assert!(gate
        .merge_gate()
        .admit(&target, &merge(1, 0, &touched))
        .is_ok());
    assert_eq!(
        gate.merge_gate()
            .admit(&target, &merge(1, 0, &touched).source_facts(&source))
            .err(),
        Some(Error::RowsOutOfReach {
            ability: Ability::Read,
            branch: FEATURE,
            unreachable: 1,
        })
    );
}
