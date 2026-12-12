//! Differential checks against the ordinary eager grant projection.
use super::effect_ledger::{intent, provider};
use super::fixture::{clock, label, open, principal, schema};
use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_relational::{
    no_note, DriverOutcome, DurabilityPolicy, EffectPosture, Error, ForkGrantCeiling, ForkPlan,
    ForkProtection, MAIN,
};
use worth_store::RamDisk;

#[test]
fn nested_grants_match_eager_copy_through_replacement_revocation_and_reopen() {
    let disk = RamDisk::new();
    let clock = clock();
    let home = open(&disk, schema(), &clock);
    let target = GrantTarget::Branch;
    let all = Rights::of(&[Ability::Enter, Ability::Commit, Ability::Fork]);
    let grant = |id, subject, b| Grant::allow(principal(id), principal(subject), all, target(b));
    let source = vec![
        grant(1, 10, MAIN),
        grant(2, 20, MAIN),
        grant(3, 30, MAIN),
        Grant::deny(principal(4), principal(40), all, target(MAIN)),
        grant(5, 50, MAIN).emergency(MAIN),
    ];
    home.act(MAIN, |tx| {
        for g in &source {
            tx.grant(g)?;
        }
        Ok(())
    })
    .unwrap();
    let ceiling = ForkGrantCeiling::at_most(Rights::of(&[Ability::Enter, Ability::Fork]));
    let first = home
        .fork(
            MAIN,
            ForkPlan {
                durability: DurabilityPolicy::PowerLossDurable,
                ceiling,
                protection: ForkProtection::Inherit,
                by: None,
            },
            no_note,
        )
        .unwrap();
    let eager: Vec<_> = source
        .iter()
        .filter_map(|g| ceiling.clamp(g, first))
        .collect();
    assert_eq!(home.grants_on(target(first)).unwrap(), eager);
    home.act(MAIN, |tx| {
        tx.grant(&grant(2, 200, first))?;
        tx.revoke(target(first), principal(3))?;
        tx.revoke(target(MAIN), principal(1))
    })
    .unwrap();
    let child = home
        .fork(first, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    let inherited = [eager[0], grant(2, 200, first), eager[3]];
    let expected: Vec<_> = inherited
        .iter()
        .filter_map(|g| ForkGrantCeiling::inherit_all().clamp(g, child))
        .collect();
    home.act(MAIN, |tx| tx.revoke(target(first), principal(2)))
        .unwrap();
    home.delete_branch::<Error>(first, None, |_| Ok(()))
        .unwrap();
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk, schema(), &clock);
    let actual = home.grants_on(target(child)).unwrap();
    assert_eq!(actual, expected);
    let vector = include_str!("../../../../proofs/lean/relational/Environment.lean");
    let bit = |g: &Grant| u8::from(g.rights().contains(Ability::Commit));
    let observed = [
        bit(&source[0]),
        bit(&eager[0]),
        bit(&actual[0]),
        bit(&actual[1]),
    ];
    assert!(vector.contains(&format!("def vector : List Nat := {observed:?}")));
    let none = home
        .fork(
            child,
            ForkPlan {
                ceiling: ForkGrantCeiling::nothing(),
                ..ForkPlan::from(DurabilityPolicy::PowerLossDurable)
            },
            no_note,
        )
        .unwrap();
    assert_eq!(
        home.grants_on(target(none)).unwrap(),
        [ForkGrantCeiling::nothing().clamp(&actual[2], none).unwrap()]
    );
}

#[test]
fn ordinary_branch_cannot_cancel_parent_or_drive_after_recovery() {
    let disk = RamDisk::new();
    let clock = clock();
    let home = open(&disk, schema(), &clock);
    let (_, receipt) = home
        .act(MAIN, |tx| {
            label(tx, "production", 1);
            tx.enqueue_effect(intent(1));
            Ok(())
        })
        .unwrap();
    let parent = receipt.effects()[0];
    let child = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    home.undo(child, None).unwrap();
    assert_eq!(home.due_effects(2).unwrap()[0].id(), parent);
    let (_, receipt) = home
        .act(child, |tx| {
            tx.enqueue_effect(intent(2));
            Ok(())
        })
        .unwrap();
    let held = receipt.effects()[0];
    assert!(home
        .act(child, |tx| tx.set_principal(principal(1), true))
        .is_err());
    assert!(home
        .act(child, |tx| tx.put_record(principal(1), Vec::new()))
        .is_err());
    assert!(home
        .act(child, |tx| tx
            .revoke(GrantTarget::Branch(MAIN), principal(1)))
        .is_err());
    drop(home);
    let home = open(&disk, schema(), &clock);
    home.set_effect_posture(EffectPosture::Live).unwrap();
    let driver = provider(DriverOutcome::Completed);
    assert_eq!(home.drive_effects(&driver, 10).unwrap().dispatched, 1);
    assert_eq!(driver.sent.lock().unwrap().len(), 1);
    assert_eq!(home.effect(held).unwrap().origin(), child);
    assert!(home.claim_effect(held).is_err());
    assert!(home
        .reconcile_effect(held, DriverOutcome::Completed)
        .is_err());
}
