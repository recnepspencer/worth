//! Forked grants through replacement, revocation and recovery.
mod admission;
mod retirement;
mod review;
use super::effect_ledger::{intent, provider};
use super::fixture::unbounded_work;
use super::fixture::{clock, label, listed, open, principal, schema};
use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::{ForkNote, ForkPlan, ForkProtection, ReplayActor};
use worth_relational::{
    DriverOutcome, DurabilityPolicy, EffectPosture, Error, ForkGrantCeiling, MAIN,
};
use worth_store::RamDisk;

#[test]
fn nested_grants_keep_their_ceiling_through_replacement_revocation_and_reopen() {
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
            ForkNote::None,
        )
        .unwrap();
    let rights = Rights::of(&[Ability::Enter, Ability::Fork]);
    let limited =
        |id, subject, b| Grant::allow(principal(id), principal(subject), rights, target(b));
    let deny = |b| Grant::deny(principal(4), principal(40), all, target(b));
    let eager = [
        limited(1, 10, first),
        limited(2, 20, first),
        limited(3, 30, first),
        deny(first),
    ];
    assert_eq!(listed(&home, target(first)), eager);
    home.act(MAIN, |tx| {
        tx.grant(&grant(2, 200, first))?;
        tx.revoke(target(first), principal(3))?;
        tx.revoke(target(MAIN), principal(1))
    })
    .unwrap();
    let child = home
        .fork(first, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let expected = [limited(1, 10, child), grant(2, 200, child), deny(child)];
    home.act(MAIN, |tx| tx.revoke(target(first), principal(2)))
        .unwrap();
    home.delete_branch(first, None, worth_home::DeleteNote::None)
        .unwrap();
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk, schema(), &clock);
    let actual = listed(&home, target(child));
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
            ForkNote::None,
        )
        .unwrap();
    assert_eq!(listed(&home, target(none)), [deny(none)]);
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
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.undo(&home.expected_head(child).unwrap(), None)
        .unwrap();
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
    assert_eq!(
        home.effect(parent).unwrap().state(),
        worth_relational::EffectState::Completed
    );
    assert!(home
        .effect_pin(held, &intent(2).key(home.home_id()))
        .is_err());
    assert!(home.resume_probe(held, 0).is_err());
    assert_eq!(home.next_due().unwrap(), None);
}

#[test]
fn lifecycle_notes_cannot_overwrite_or_remove_production_records() {
    use worth_value::Value;
    let home = open(&RamDisk::new(), schema(), &clock());
    let (actor, record) = (principal(9), principal(10));
    home.act(MAIN, |tx| {
        tx.set_principal(actor, true)?;
        tx.grant(&Grant::allow(
            principal(7),
            actor,
            Rights::of(&[Ability::Enter, Ability::Delete, Ability::Fork]),
            GrantTarget::Branch(MAIN),
        ))
    })
    .unwrap();
    let original = Some(vec![Value::UInt(1)]);
    home.act(MAIN, |tx| tx.put_record(record, original.clone().unwrap()))
        .unwrap();
    let plan = ForkPlan {
        by: Some(actor),
        ..ForkPlan::from(DurabilityPolicy::PowerLossDurable)
    };
    let preview = home.fork(MAIN, plan, ForkNote::None).unwrap();
    let fork = home.fork(preview, plan, ForkNote::Bookmark("illegal".into()));
    assert!(matches!(fork, Err(Error::Schema(_))));
    let delete = home.delete_branch(
        preview,
        Some(actor),
        worth_home::DeleteNote::Name("another".into()),
    );
    assert!(matches!(delete, Err(Error::Schema(_))));
    assert_eq!(home.home_records().unwrap().get(record).unwrap(), original);
    home.branch(preview).unwrap();
}

fn private_fields(entity: worth_id::EntityId) -> Vec<worth_value::Value> {
    use worth_value::{seal_secret, KmsScope, LocalKmsProvider, SecretBinding, SecretInput, Value};
    let binding = SecretBinding {
        home: worth_id::HomeId::from_bytes([9; 16]),
        entity,
        aspect: "private",
        field: "secret",
        scope: &KmsScope::new("test").unwrap(),
    };
    let secret = seal_secret(
        &LocalKmsProvider::from_master_key([5; 32]),
        binding,
        &SecretInput::new(&"token".to_string()).unwrap(),
    )
    .unwrap();
    vec![Value::Int(1), Value::Int(2), Value::secret(secret)]
}

#[test]
fn production_timers_and_secrets_follow_head_merge_and_pick_but_stay_inert() {
    use super::fixture::PRIVATE;
    use super::schedule_firing::spec;
    use worth_value::Value;
    let disk = RamDisk::new();
    let time = clock();
    let home = open(&disk, schema(), &time);
    let (entity, _) = home.act(MAIN, |tx| Ok(label(tx, "keeper", 1))).unwrap();
    let diverged = home
        .fork(
            MAIN,
            DurabilityPolicy::PowerLossDurable,
            ForkNote::Name("review".into()),
        )
        .unwrap();
    let [fast, pick] = [(); 2].map(|_| {
        home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap()
    });
    home.act(diverged, |tx| {
        label(tx, "independent", 2);
        Ok(())
    })
    .unwrap();
    let fields = private_fields(entity);
    assert!(matches!(
        home.act(fast, |tx| tx.put(entity, PRIVATE, fields.clone())),
        Err(Error::EffectPosture { .. })
    ));
    assert!(matches!(
        home.act(fast, |tx| tx.define_schedule(spec())),
        Err(Error::EffectPosture { .. })
    ));
    let (_, receipt) = home
        .act(MAIN, |tx| {
            tx.put(entity, PRIVATE, fields.clone())?;
            tx.define_schedule(spec())
        })
        .unwrap();
    for target in [fast, diverged] {
        let plan = home
            .preview_merge(target, MAIN, &Default::default(), &unbounded_work())
            .unwrap();
        assert_eq!(plan.fast_forward, target == fast);
        assert!(plan.conflicts.is_empty());
        home.merge_branch(target, MAIN, &Default::default(), None)
            .unwrap();
    }
    let merge = home.branch(diverged).unwrap().head();
    home.undo(&home.expected_head(diverged).unwrap(), None)
        .unwrap();
    assert_eq!(
        home.act(diverged, |tx| tx.get(entity, PRIVATE)).unwrap().0,
        None
    );
    home.reapply_undone_merge(diverged, merge, ReplayActor::System, None)
        .unwrap();
    let mut tamper = |tx: &mut worth_relational::Tx| {
        let mut altered = fields.clone();
        altered[0] = Value::Int(99);
        tx.put(entity, PRIVATE, altered)
    };
    assert!(matches!(
        home.cherry_pick(
            pick,
            receipt.commit().unwrap(),
            ReplayActor::System,
            Some(&mut tamper)
        ),
        Err(Error::EffectPosture { .. })
    ));
    home.cherry_pick(pick, receipt.commit().unwrap(), ReplayActor::System, None)
        .unwrap();
    drop(home);
    let home = open(&disk, schema(), &time);
    for target in [fast, diverged, pick] {
        assert!(home.fire_due(target).unwrap().is_empty());
        let (actual, _) = home.act(target, |tx| tx.get(entity, PRIVATE)).unwrap();
        assert_eq!(actual.as_ref(), Some(&fields));
        assert!(matches!(
            home.act(target, |tx| tx.remove(entity, PRIVATE)),
            Err(Error::EffectPosture { .. })
        ));
    }
}

#[test]
fn checkpoint_links_match_the_nested_fork_trace() {
    use worth_store::{PageRef, RamMedia, Store, StoreConfig};
    let disk = RamDisk::new();
    let time = clock();
    let home = open(&disk, schema(), &time);
    let grant = |branch, holder| {
        Grant::allow(
            principal(11),
            principal(holder),
            Rights::of(&[Ability::Enter]),
            GrantTarget::Branch(branch),
        )
    };
    home.act(MAIN, |tx| {
        label(tx, "shared-page", 1);
        tx.set_principal(principal(21), true)?;
        tx.grant(&grant(MAIN, 21))
    })
    .unwrap();
    home.checkpoint().unwrap();
    let fork = |from| {
        home.fork(from, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap()
    };
    let first = fork(MAIN);
    home.act(MAIN, |tx| tx.grant(&grant(first, 22))).unwrap();
    home.checkpoint().unwrap();
    let before = home.tree_persists().unwrap();
    let child = fork(first);
    let nested = fork(child);
    home.checkpoint().unwrap();
    assert_eq!(
        home.tree_persists().unwrap(),
        before,
        "no tree materialized by a fork"
    );
    drop(home);
    let home = open(&disk, schema(), &time);
    let head = home.branch(MAIN).unwrap().head();
    for branch in [first, child, nested] {
        assert_eq!(home.branch(branch).unwrap().head(), head);
    }
    drop(home);

    // The manifest links home rows, the grant roots in branch order,
    // then the two graph trees. The ordinal leaf links genesis writes,
    // the only user commit's writes, then its row tree and indexes.
    let config = StoreConfig::new(worth_id::HomeId::from_bytes([9; 16]));
    let (store, recovery) = Store::open(RamMedia::new(&disk), config).unwrap();
    let pages = store.pages();
    let links = pages.children(recovery.roots()[0]).unwrap();
    // Derived heads can follow the graph. Locate the two consecutive
    // trees containing the admitted head, independently of grant count.
    let has_head = |page| {
        pages
            .read(page)
            .unwrap()
            .windows(32)
            .any(|w| w == head.to_bytes())
    };
    let ids = links
        .windows(2)
        .position(|pair| has_head(pair[0]) && has_head(pair[1]))
        .unwrap_or_else(|| {
            let layout: Vec<_> = links
                .iter()
                .map(|&p| (p, has_head(p), pages.children(p).unwrap().len()))
                .collect();
            panic!("missing graph roots {layout:?}");
        });
    let grants = &links[1..ids];
    let commits = links[ids + 1];
    let rows = pages.children(commits).unwrap()[2];
    assert!(pages
        .read(rows)
        .unwrap()
        .windows(11)
        .any(|w| w == b"shared-page"));

    // Use identities, not page contents. An extra link or a byte-identical
    // replacement for a shared root must fail the very same vector.
    let conforms = |links: &[PageRef]| {
        let mut identities = Vec::new();
        let mut observed = Vec::new();
        for pair in links.chunks(2) {
            for page in std::iter::once(&rows).chain(pair) {
                if !identities.contains(page) {
                    identities.push(*page);
                }
                observed.push(identities.iter().position(|p| p == page).unwrap());
            }
        }
        include_str!("../../../../proofs/lean/relational/Environment.lean")
            .contains(&format!("def rootVector : List Nat := {observed:?}"))
    };
    assert!(conforms(grants), "{links:?}");
    let mut mutant = grants.to_vec();
    mutant.push(grants[1]);
    assert!(!conforms(&mutant));
    mutant.pop();
    let old = grants[4];
    mutant[4] = pages
        .write(&pages.read(old).unwrap(), &pages.children(old).unwrap())
        .unwrap();
    assert!(!conforms(&mutant));
}
