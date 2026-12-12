//! A decision through the branch index must agree with the projected
//! grants, including when an older grant is shadowed locally.
use super::*;

#[test]
fn a_group_deny_dominates_and_removing_the_last_post_cut_allow_closes_the_branch() {
    let disk = RamDisk::new();
    let time = clock();
    let home = open(&disk, schema(), &time);
    let (actor, group) = (principal(7), principal(8));
    let rights = Rights::of(&[Ability::Fork]);
    let target = GrantTarget::Branch;
    let allow = |id, branch| Grant::allow(principal(id), actor, rights, target(branch));
    home.act(MAIN, |tx| {
        tx.set_principal(actor, true)?;
        tx.add_member(actor, group)?;
        tx.grant(&allow(11, MAIN))?;
        tx.grant(&allow(12, MAIN))?;
        tx.grant(&Grant::deny(principal(13), group, rights, target(MAIN)))
    })
    .unwrap();
    let plan = ForkPlan::from(DurabilityPolicy::PowerLossDurable);
    let narrowed = home
        .fork(
            MAIN,
            ForkPlan {
                ceiling: ForkGrantCeiling::nothing(),
                ..plan
            },
            ForkNote::None,
        )
        .unwrap();
    let allowed = |branch| {
        home.view(branch, actor, None)
            .unwrap()
            .allows_on_branch(Ability::Fork)
            .unwrap()
    };
    assert!(!allowed(MAIN));
    home.act(MAIN, |tx| tx.revoke(target(MAIN), principal(13)))
        .unwrap();
    assert!(allowed(MAIN));
    home.act(MAIN, |tx| tx.grant(&allow(11, narrowed))).unwrap();
    assert!(!allowed(narrowed));
    home.act(MAIN, |tx| tx.revoke(target(narrowed), principal(13)))
        .unwrap();
    assert!(allowed(narrowed));
    let child = home.fork(narrowed, plan, ForkNote::None).unwrap();
    home.act(MAIN, |tx| tx.revoke(target(narrowed), principal(11)))
        .unwrap();
    assert!(!allowed(narrowed));
    assert!(allowed(child));
    home.act(MAIN, |tx| {
        tx.grant(&Grant::allow(
            principal(11),
            principal(40),
            rights,
            target(child),
        ))
    })
    .unwrap();
    assert!(!allowed(child));
    home.checkpoint().unwrap();
    drop(home);
    let reopened = open(&disk, schema(), &time);
    for (branch, expected) in [(MAIN, true), (narrowed, false), (child, false)] {
        assert_eq!(
            reopened
                .view(branch, actor, None)
                .unwrap()
                .allows_on_branch(Ability::Fork)
                .unwrap(),
            expected
        );
    }
}

#[test]
fn admission_follows_the_local_delegation_parent_including_after_replacement() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let (actor, issuer) = (principal(1), principal(2));
    let rights = Rights::of(&[Ability::Fork]);
    let parent = |branch| {
        Grant::allow(principal(3), issuer, rights, GrantTarget::Branch(branch)).delegable()
    };
    home.act(MAIN, |tx| {
        tx.set_principal(actor, true)?;
        tx.set_principal(issuer, true)?;
        tx.grant(&parent(MAIN))?;
        tx.grant(
            &Grant::allow(principal(4), actor, rights, GrantTarget::Branch(MAIN))
                .delegated_from(principal(3)),
        )
    })
    .unwrap();
    let plan = ForkPlan {
        by: Some(actor),
        ..ForkPlan::from(DurabilityPolicy::PowerLossDurable)
    };
    let child = home.fork(MAIN, plan, ForkNote::None).unwrap();
    home.act(MAIN, |tx| {
        tx.revoke(GrantTarget::Branch(child), principal(3))
    })
    .unwrap();
    assert!(matches!(
        home.fork(child, plan, ForkNote::None),
        Err(Error::Authz(_))
    ));
    home.act(MAIN, |tx| tx.grant(&parent(child))).unwrap();
    home.fork(child, plan, ForkNote::None).unwrap();
}

#[test]
fn a_timed_deny_with_a_parent_keeps_its_own_window_and_posture_deadlines() {
    use std::time::Duration;
    use worth_value::Timestamp;

    let disk = RamDisk::new();
    let time = clock();
    let actor = principal(1);
    let target = GrantTarget::Branch(MAIN);
    let rights = Rights::of(&[Ability::Fork]);
    let start = Timestamp::from_unix_micros(1_000_001);
    let end = Timestamp::from_unix_micros(1_000_003);
    {
        let home = open(&disk, schema(), &time);
        home.act(MAIN, |tx| {
            tx.set_principal(actor, true)?;
            tx.grant(&Grant::allow(
                principal(2),
                actor,
                Rights::of(&[Ability::Fork, Ability::Enter]),
                target,
            ))?;
            // A missing parent invalidates a delegated allow, but cannot
            // attenuate a deny. Equal expiries must retain both ids.
            for id in [3, 4] {
                tx.grant(
                    &Grant::deny(principal(id), actor, rights, target)
                        .delegated_from(principal(9))
                        .starting_at(start)
                        .expiring_at(end),
                )?;
            }
            Ok(())
        })
        .unwrap();
        home.act(MAIN, |tx| tx.revoke(target, principal(3)))
            .unwrap();
        home.checkpoint().unwrap();
    }
    let home = open(&disk, schema(), &time);
    let view = || home.view(MAIN, actor, None).unwrap();
    let earlier = view();
    assert!(earlier.allows_on_branch(Ability::Fork).unwrap());
    let subscription = home.subscribe(MAIN, actor).unwrap();
    assert_eq!(subscription.next_posture_boundary().unwrap(), Some(start));
    time.advance(Duration::from_micros(1)).unwrap();
    let at_start = view();
    assert!(!at_start.allows_on_branch(Ability::Fork).unwrap());
    let active = at_start.posture().unwrap();
    assert_ne!(earlier.posture().unwrap(), active);
    assert_eq!(home.next_posture_boundary(MAIN, actor).unwrap(), Some(end));
    time.advance(Duration::from_micros(1)).unwrap();
    assert!(!view().allows_on_branch(Ability::Fork).unwrap());
    assert_eq!(view().posture().unwrap(), active);
    time.advance(Duration::from_micros(1)).unwrap();
    assert!(view().allows_on_branch(Ability::Fork).unwrap());
    assert_ne!(view().posture().unwrap(), active);
    assert!(!at_start.allows_on_branch(Ability::Fork).unwrap());
    assert_eq!(home.next_posture_boundary(MAIN, actor).unwrap(), None);
}

#[test]
fn changing_a_delegated_allow_replaces_its_expiry_in_the_inherited_index() {
    use worth_value::Timestamp;
    let home = open(&RamDisk::new(), schema(), &clock());
    let (actor, issuer) = (principal(1), principal(2));
    let rights = Rights::of(&[Ability::Fork]);
    let allow = |branch, end| {
        Grant::allow(principal(4), actor, rights, GrantTarget::Branch(branch))
            .delegated_from(principal(3))
            .expiring_at(Timestamp::from_unix_micros(end))
    };
    home.act(MAIN, |tx| {
        tx.set_principal(actor, true)?;
        tx.set_principal(issuer, true)?;
        tx.grant(
            &Grant::allow(principal(3), issuer, rights, GrantTarget::Branch(MAIN)).delegable(),
        )?;
        tx.grant(&allow(MAIN, 1_000_000))
    })
    .unwrap();
    let child = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let allows = |branch| {
        home.view(branch, actor, None)
            .unwrap()
            .allows_on_branch(Ability::Fork)
            .unwrap()
    };
    assert!(!allows(child));
    home.act(MAIN, |tx| tx.grant(&allow(child, i64::MAX)))
        .unwrap();
    assert!(allows(child));
    assert!(!allows(MAIN));
    home.act(MAIN, |tx| {
        tx.revoke(GrantTarget::Branch(child), principal(3))
    })
    .unwrap();
    assert!(!allows(child));
}
