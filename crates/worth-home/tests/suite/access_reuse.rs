//! Repeated public reads, including stale pins, forked heads and clock-only changes.
use std::time::Duration;

use super::fixture::{admit, clock, home, labelled, on, open, principal, schema, LABEL, SCOPE};
use worth_authz::{Ability, Grant, GrantTarget, PurposeId, Rights};
use worth_home::ForkNote;
use worth_id::{EntityId, TableId};
use worth_relational::{DurabilityPolicy, Reader, MAIN};
use worth_store::RamDisk;
use worth_value::Timestamp;

#[test]
fn repeated_views_share_one_resolution_until_a_group_grant_boundary() {
    let time = clock();
    let home = open(&RamDisk::new(), schema(), &time);
    let (reader, group) = (principal(1), principal(2));
    let item = labelled(&home, "item", 1);
    admit(&home, reader, SCOPE, &[]);
    let grant = Grant::allow(
        principal(9),
        group,
        Rights::of(&[Ability::Read]),
        GrantTarget::Scope(SCOPE),
    )
    .starting_at(Timestamp::from_unix_micros(1_000_002))
    .expiring_at(Timestamp::from_unix_micros(1_000_004));
    home.act(MAIN, |tx| {
        tx.add_member(reader, group)?;
        tx.grant(&grant)
    })
    .unwrap();
    let before = home.access_resolutions();
    let view = || home.view(MAIN, reader, None).unwrap();
    let old = view();
    let mut previous = None;
    for (offset, visible, work) in [
        (0, false, 1),
        (1, false, 1),
        (2, true, 2),
        (3, true, 2),
        (4, false, 3),
    ] {
        if offset != 0 {
            time.advance(Duration::from_micros(1)).unwrap();
        }
        for _ in 0..3 {
            let pin = view();
            assert!(pin.allows_on_branch(Ability::Enter).unwrap());
            assert_eq!(pin.get(item, LABEL).unwrap().is_some(), visible);
        }
        let digest = view().posture().unwrap();
        assert_eq!(home.posture(MAIN, reader).unwrap(), digest);
        if let Some(last) = previous {
            assert_eq!(last != digest, offset == 2 || offset == 4);
        }
        previous = Some(digest);
        assert_eq!(home.access_resolutions() - before, work);
    }
    assert!(!old.exists(item).unwrap());
    assert_eq!(
        home.access_resolutions() - before,
        4,
        "older instants cannot hit a newer window"
    );
}

#[test]
fn divergent_heads_with_equal_relation_epochs_and_distinct_readers_never_share_a_seed() {
    let home = home();
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let item = labelled(&home, "common", 1);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    on(&home, fork, "other");
    on(&home, MAIN, "main");
    let deny = Grant::deny(
        principal(5),
        reader,
        Rights::of(&[Ability::Read]),
        GrantTarget::Branch(fork),
    );
    home.act(MAIN, |tx| tx.grant(&deny)).unwrap();
    let left = home.view(MAIN, reader, None).unwrap();
    let right = home.view(fork, reader, None).unwrap();
    assert_ne!(left.commit(), right.commit());
    assert_eq!(left.relation_epoch(), right.relation_epoch());
    let start = home.access_resolutions();
    assert!(left.exists(item).unwrap());
    assert!(!right.exists(item).unwrap());
    assert!(left.exists(item).unwrap());
    let audit = Reader::new(reader).for_purpose(Some(PurposeId::new(9)));
    assert!(home.view(MAIN, audit, None).unwrap().exists(item).unwrap());
    assert!(!home
        .view(MAIN, principal(2), None)
        .unwrap()
        .exists(item)
        .unwrap());
    assert_eq!(home.access_resolutions() - start, 5);
    home.act(MAIN, |tx| tx.set_principal(reader, false))
        .unwrap();
    assert!(!home.view(MAIN, reader, None).unwrap().exists(item).unwrap());
    assert!(left.exists(item).unwrap());
}

#[test]
fn an_unrelated_hidden_override_changes_work_but_no_disclosed_field_or_posture() {
    let observe = |hidden: bool| {
        let home = home();
        let reader = principal(1);
        admit(&home, reader, SCOPE, &[Ability::Read]);
        let item = labelled(&home, "visible", 4);
        let pin = || home.view(MAIN, reader, None).unwrap();
        assert!(pin().exists(item).unwrap());
        if hidden {
            let id = EntityId::new(TableId::new(93), 1, 0);
            let deny = Grant::deny(
                id,
                principal(2),
                Rights::of(&[Ability::Read]),
                GrantTarget::Entity(item),
            );
            home.act(MAIN, |tx| tx.grant(&deny)).unwrap();
        }
        let view = pin();
        let field = view.get(item, LABEL).unwrap().unwrap();
        assert_eq!(pin().get(item, LABEL).unwrap(), Some(field.clone()));
        (field, view.posture().unwrap())
    };
    assert_eq!(observe(false), observe(true));
}
