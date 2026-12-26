//! A settled row is disclosed by the authored rows it was computed from:
//! all of them, each judged where it is, and never by a grant of its own.

use worth_authz::{
    Ability, Access, Audience, Authorizer, Decision, DenialReason, Disclosure, DisclosureReads,
    FieldPolicy, GrantTarget, PartitionAccess, RebacPolicy, Rights, RowShape,
};
use worth_id::ScopeKey;

use super::world::{at, principal, rights, row, settled, FactWorld, MAIN};

const READ: Rights = Rights::NONE.with(Ability::Read);

fn scope(raw: u64) -> ScopeKey {
    ScopeKey::__from_raw_storage(raw)
}

fn access<'a>(world: &'a FactWorld, policy: &'a RebacPolicy) -> Access<'a> {
    Authorizer::new(world, policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access")
}

/// Principal 1 reads `scopes`; settled row 0 rests on row 1 of scopes 1 to 3.
fn three_witnesses(scopes: &[u64]) -> FactWorld {
    let mut world = FactWorld::new();
    world.allow_scopes(principal(1), &[Ability::Read], scopes);
    world.settle(settled(0), &[1, 2, 3].map(|scope| row(scope, 1).entity()));
    world
}

fn sees(world: &FactWorld) -> bool {
    let policy = RebacPolicy::new();
    let disclosure = Disclosure::at_head(access(world, &policy));
    let visible = disclosure
        .row(settled(0), &RowShape::new([]))
        .expect("decided")
        .is_visible();
    assert_eq!(visible, disclosure.allows(settled(0), READ).expect("asked"));
    assert_eq!(
        visible,
        !disclosure.rights(settled(0)).expect("rights").is_empty()
    );
    visible
}

#[test]
fn only_a_reader_of_every_witness_sees_the_settled_row() {
    for seen in 0u64..8 {
        let scopes: Vec<u64> = (1..=3).filter(|n| seen >> (n - 1) & 1 == 1).collect();
        assert_eq!(sees(&three_witnesses(&scopes)), seen == 7, "{scopes:?}");
    }
}

#[test]
fn a_settled_row_without_witnesses_is_hidden_from_everyone() {
    let mut world = three_witnesses(&[1, 2, 3]);
    world.settle(settled(0), &[]);
    assert!(!sees(&world));
}

#[test]
fn a_witness_absent_from_the_snapshot_hides_the_settled_row() {
    let mut world = three_witnesses(&[1, 2, 3]);
    world.move_to(row(2, 1).entity(), None);
    assert!(!sees(&world));
}

#[test]
fn a_settled_row_has_the_rights_shared_by_its_witnesses_and_never_a_write() {
    let mut world = FactWorld::new();
    let all = [Ability::Read, Ability::ReadSensitive, Ability::Write];
    world.allow_scopes(principal(1), &all, &[1, 2]);
    world.allow_scopes(principal(1), &[Ability::Read, Ability::Write], &[3]);
    world.settle(settled(0), &[1, 2, 3].map(|scope| row(scope, 1).entity()));
    let policy = RebacPolicy::new();
    let disclosure = Disclosure::at_head(access(&world, &policy));
    assert_eq!(disclosure.rights(settled(0)).expect("rights"), READ);
    for refused in [Ability::Write, Ability::ReadSensitive] {
        let needed = rights(&[refused]);
        assert!(!disclosure.allows(settled(0), needed).expect("asked"));
    }
    let shape = RowShape::new([FieldPolicy::Open, FieldPolicy::Sensitive]);
    let seen = disclosure.row(settled(0), &shape).expect("decided");
    assert!(seen.is_visible());
}

#[test]
fn no_grant_on_a_settled_row_or_its_partition_discloses_it() {
    let mut world = three_witnesses(&[1, 2]);
    let every = [Ability::Read, Ability::Write];
    let own = GrantTarget::Entity(settled(0).entity());
    world.allow(principal(1), &every, own);
    world.allow(
        principal(1),
        &every,
        GrantTarget::Scope(ScopeKey::WITNESSED),
    );
    assert!(!sees(&world));
    let policy = RebacPolicy::new();
    let access = access(&world, &policy);
    let refused = Decision::Denied(DenialReason::NotGranted);
    assert_eq!(
        access.rights_on_row(settled(0)).expect("rights"),
        Rights::NONE
    );
    assert_eq!(access.decide(settled(0), READ).expect("asked"), refused);
    assert_eq!(
        access.check_scope(Ability::Write, ScopeKey::WITNESSED),
        refused
    );
    for needs in [Rights::NONE, READ] {
        let whole = access.partition_access(ScopeKey::WITNESSED, needs);
        assert_ne!(whole, PartitionAccess::Whole);
    }
}

/// Reads settled row 0 in `then`, and answers whether it may be released
/// once `now` is the head: by every requirement, and by the witnesses alone.
fn released(then: &FactWorld, now: &FactWorld) -> [bool; 2] {
    let policy = RebacPolicy::new();
    let reads = DisclosureReads::default();
    let held = Disclosure::at_head(access(then, &policy)).recording(&reads);
    assert!(held.allows(settled(0), READ).expect("asked"));
    let head = Disclosure::at_head(access(now, &policy));
    [
        reads.still_allowed(&head).expect("judged"),
        reads.witnesses_still_allowed(&head).expect("judged"),
    ]
}

#[test]
fn a_held_answer_outlives_the_settled_row_but_no_right_to_a_witness() {
    let then = three_witnesses(&[1, 2, 3]);
    let mut retracted = then.clone();
    retracted.settled.clear();
    assert_eq!(released(&then, &retracted), [true; 2]);
    for hidden in 1..=3 {
        let kept: Vec<u64> = (1..=3).filter(|scope| *scope != hidden).collect();
        assert_eq!(released(&then, &three_witnesses(&kept)), [false; 2]);
    }
}

#[test]
fn a_held_answer_asks_the_head_about_the_partition_a_witness_moved_to() {
    // Both sides grant scopes 1 to 3 and 5, so only the move differs.
    let then = three_witnesses(&[1, 2, 3, 5]);
    for (to, stands) in [(4, false), (5, true)] {
        let mut now = then.clone();
        now.move_to(row(2, 1).entity(), Some(scope(to)));
        assert_eq!(released(&then, &now), [stands; 2], "moved to {to}");
    }
}

#[test]
fn a_witness_deleted_at_the_head_is_judged_where_it_was_read() {
    let then = three_witnesses(&[1, 2, 3]);
    for (scopes, stands) in [(&[1, 2, 3][..], true), (&[1, 3][..], false)] {
        let mut now = three_witnesses(scopes);
        now.settled.clear();
        now.move_to(row(2, 1).entity(), None);
        assert_eq!(released(&then, &now), [stands; 2]);
    }
}

#[test]
fn a_historical_read_judges_each_witness_at_its_snapshot_and_at_the_head() {
    let policy = RebacPolicy::new();
    let moved = |from: u64, to: u64| {
        let then = {
            let mut world = three_witnesses(&[1, 2, 3]);
            world.move_to(row(2, 1).entity(), Some(scope(from)));
            world
        };
        let mut now = then.clone();
        now.settled.clear();
        now.move_to(row(2, 1).entity(), Some(scope(to)));
        let fenced = Disclosure::fenced(access(&then, &policy), access(&now, &policy));
        fenced
            .expect("one principal")
            .allows(settled(0), READ)
            .expect("asked")
    };
    assert!(moved(2, 2) && moved(2, 3));
    assert!(!moved(2, 4), "hidden at the head");
    assert!(!moved(4, 2), "hidden at the snapshot");
}

#[test]
fn a_kept_answer_carries_every_witness_and_the_rights_it_used() {
    let world = three_witnesses(&[1, 2, 3]);
    let policy = RebacPolicy::new();
    let reads = DisclosureReads::default();
    let held = Disclosure::at_head(access(&world, &policy)).recording(&reads);
    held.row(settled(0), &RowShape::new([])).expect("decided");
    let kept: Vec<_> = (1..=3)
        .map(|n| (row(n, 1).entity(), scope(n), READ))
        .collect();
    assert_eq!(reads.witnesses(MAIN), kept);
    let later = three_witnesses(&[1, 3]);
    let now = Disclosure::at_head(access(&later, &policy));
    let stands: Vec<_> = kept
        .iter()
        .map(|&(entity, last, used)| now.rely_on_witness(entity, last, used).expect("asked"))
        .collect();
    assert_eq!(stands, [true, false, true]);
}

#[test]
fn a_row_of_three_witnesses_is_seen_by_readers_of_all_three() {
    use super::lean_conformance::{definition, numbers};
    let paths = include_str!(
        "../../../../proofs/lean/composition/witnessed_settlement/WitnessRelease.lean"
    );
    let pairs =
        include_str!("../../../../proofs/lean/composition/witnessed_settlement/SettledPairs.lean");
    let seen = numbers(definition(paths, "visibilityVector"));
    assert_eq!(seen, numbers(definition(pairs, "flattenedVector")));
    for (mask, visible) in seen.into_iter().enumerate() {
        let granted: Vec<_> = (1..=3).filter(|n| mask & (1 << (n - 1)) != 0).collect();
        assert_eq!(u64::from(sees(&three_witnesses(&granted))), visible);
    }
}
