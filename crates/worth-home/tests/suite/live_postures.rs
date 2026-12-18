//! A live subscription follows its audience's authority, not only its
//! rows: a revocation that writes no row of the branch still wakes it and
//! leaves it lagged, a grant to someone else leaves it be, and a grant
//! window lapsing with no commit at all is found at the instant
//! `next_posture_boundary` named. A relation move through entities the
//! audience cannot read still wakes it when it decides the rights of one
//! it can: through inheritance, a path rule's hops or a hop predicate,
//! whatever footprint the subscription watches. A move through nothing it
//! sees, before or after, is readopted silently, and a lag drained in the
//! same poll forgets that adoption, whichever came first.

mod dependencies;
mod edges;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_authz::{
    Ability, Comparison, FieldRef, Grant, GrantTarget, Hop, HopPredicate, PathRule, RebacPolicy,
    RelationKind, Rights,
};
use worth_home::{Home, Subscription};
use worth_id::{EntityId, TableId};
use worth_relational::{WatchFootprint, MAIN};
use worth_store::RamDisk;
use worth_value::{Timestamp, Value};

use super::fixture::{
    admit, clock, home, labelled, open, principal, schema, schema_under, told, LABEL, LINK, NODE,
    NOTE, OWNS, SCOPE,
};

fn woken(subscription: &Subscription) -> Arc<AtomicUsize> {
    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    subscription
        .on_dirty(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    count
}

#[test]
fn a_revocation_writing_no_row_wakes_the_subscription_lagged() {
    let home = home();
    let reader = principal(3);
    let grant = admit(&home, reader, SCOPE, &[Ability::Read]);
    let subscription = home.subscribe(MAIN, reader).unwrap();
    let wakes = woken(&subscription);
    assert_eq!(told(&subscription), (Vec::new(), 0));
    home.act(MAIN, |tx| tx.revoke(GrantTarget::Scope(SCOPE), grant))
        .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "woken by the revocation");
    let (changes, missed) = told(&subscription);
    assert!(changes.is_empty());
    assert_eq!(missed, 1, "resynchronizes under the new authority");
    assert_eq!(told(&subscription), (Vec::new(), 0));
}

#[test]
fn authority_reaching_someone_else_leaves_the_subscription_be() {
    let home = home();
    let reader = principal(3);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let subscription = home.subscribe(MAIN, reader).unwrap();
    let wakes = woken(&subscription);
    admit(&home, principal(4), SCOPE, &[Ability::Read]);
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    assert_eq!(told(&subscription), (Vec::new(), 0));
}

#[test]
fn a_grant_lapsing_with_no_commit_is_found_at_its_boundary() {
    let clock = clock();
    let home = open(&RamDisk::new(), schema(), &clock);
    let reader = principal(3);
    let lapses = Timestamp::from_unix_micros(2_000_000);
    admit(&home, reader, SCOPE, &[]);
    let grant = Grant::allow(
        EntityId::new(TableId::new(91), 77, 0),
        reader,
        Rights::of(&[Ability::Read]),
        GrantTarget::Scope(SCOPE),
    )
    .expiring_at(lapses);
    home.act(MAIN, |tx| tx.grant(&grant)).unwrap();
    let subscription = home.subscribe(MAIN, reader).unwrap();
    assert_eq!(subscription.next_posture_boundary().unwrap(), Some(lapses));
    assert_eq!(
        home.next_posture_boundary(MAIN, principal(4)).unwrap(),
        None,
        "another principal's window is not its boundary"
    );
    clock.advance(Duration::from_millis(500)).unwrap();
    assert_eq!(told(&subscription), (Vec::new(), 0));
    clock.advance(Duration::from_millis(500)).unwrap();
    let (changes, missed) = told(&subscription);
    assert!(changes.is_empty());
    assert_eq!(missed, 1, "the lapse moved the posture with no commit");
    assert_eq!(subscription.next_posture_boundary().unwrap(), None);
    assert_eq!(told(&subscription), (Vec::new(), 0));
}

/// Grants (or, when `deny`, denies) `reader` reading `entity` alone.
fn on_entity(home: &Home, (slot, deny): (u64, bool), reader: EntityId, entity: EntityId) {
    let (id, read) = (
        EntityId::new(TableId::new(93), slot, 0),
        Rights::of(&[Ability::Read]),
    );
    let grant = match deny {
        true => Grant::deny(id, reader, read, GrantTarget::Entity(entity)),
        false => Grant::allow(id, reader, read, GrantTarget::Entity(entity)),
    };
    home.act(MAIN, |tx| tx.grant(&grant)).unwrap();
}

/// Runs `change`, which moves only relations through entities `reader`
/// cannot read, and asserts it revoked `watched` and woke `reader`'s
/// subscriptions lagged: one watching every row, and one watching only a
/// field the move never touches.
fn revokes_awake(home: &Home, reader: EntityId, watched: EntityId, change: impl FnOnce(&Home)) {
    let visible = || {
        let view = home.view(MAIN, reader, None).unwrap();
        view.get(watched, LABEL).unwrap().is_some()
    };
    assert!(visible(), "readable before the move");
    let whole = home.subscribe(MAIN, reader).unwrap();
    let narrowed = home.subscribe(MAIN, reader).unwrap();
    narrowed
        .narrow(WatchFootprint::new().with(NODE, NOTE))
        .unwrap();
    let wakes = [woken(&whole), woken(&narrowed)];
    change(home);
    assert!(!visible(), "the hidden move revoked it");
    for (subscription, wakes) in [&whole, &narrowed].into_iter().zip(wakes) {
        assert_eq!(wakes.load(Ordering::SeqCst), 1, "woken by the hidden move");
        let (changes, missed) = told(subscription);
        assert!(changes.is_empty());
        assert_eq!(missed, 1, "resynchronizes under the new authority");
    }
}

#[test]
fn a_hidden_inheriting_edge_that_brings_a_deny_wakes_the_subscription() {
    let home = home();
    let reader = principal(3);
    admit(&home, reader, SCOPE, &[]);
    let (item, middle, root) = (
        labelled(&home, "item", 1),
        labelled(&home, "middle", 1),
        labelled(&home, "root", 1),
    );
    home.act(MAIN, |tx| tx.relate(OWNS, item, middle)).unwrap();
    on_entity(&home, (1, false), reader, item);
    on_entity(&home, (2, true), reader, root);
    revokes_awake(&home, reader, item, |home| {
        home.act(MAIN, |tx| tx.relate(OWNS, middle, root)).unwrap();
    });
}

/// A row linked to something linked to its reader is withheld from it,
/// when `when` admits the middle hop.
fn linked_twice(when: Option<HopPredicate>) -> Home {
    let first = Hop::out(RelationKind::new(LINK));
    let first = match when {
        Some(predicate) => first.when(predicate),
        None => first,
    };
    let rule = PathRule::deny(Rights::of(&[Ability::Read]))
        .hop(first)
        .hop(Hop::out(RelationKind::new(LINK)));
    let policy = RebacPolicy::new().path(rule);
    open(&RamDisk::new(), schema_under(policy), &clock())
}

#[test]
fn a_hidden_hop_completing_a_path_rule_wakes_the_subscription() {
    let home = linked_twice(None);
    let (payment, clerk) = (labelled(&home, "payment", 1), labelled(&home, "clerk", 1));
    let reader = labelled(&home, "reader", 1);
    admit(&home, reader, SCOPE, &[]);
    home.act(MAIN, |tx| tx.relate(LINK, payment, clerk))
        .unwrap();
    on_entity(&home, (1, false), reader, payment);
    revokes_awake(&home, reader, payment, |home| {
        home.act(MAIN, |tx| tx.relate(LINK, clerk, reader)).unwrap();
    });
}

#[test]
fn a_hidden_field_a_hop_predicate_compares_wakes_the_subscription() {
    let escalated = HopPredicate::new(FieldRef::new(LABEL, 1), Comparison::Ge, Value::Int(5));
    let home = linked_twice(Some(escalated));
    let (ticket, incident) = (labelled(&home, "ticket", 1), labelled(&home, "incident", 1));
    let reader = labelled(&home, "reader", 1);
    admit(&home, reader, SCOPE, &[]);
    home.act(MAIN, |tx| {
        tx.relate(LINK, ticket, incident)?;
        tx.relate(LINK, incident, reader)
    })
    .unwrap();
    on_entity(&home, (1, false), reader, ticket);
    revokes_awake(&home, reader, ticket, |home| {
        let fields = vec![Value::text("incident"), Value::Int(9)];
        home.act(MAIN, |tx| tx.put(incident, LABEL, fields))
            .unwrap();
    });
}

/// A reader granted only the first entity, beside two it cannot read.
fn beside_hidden(home: &Home) -> (EntityId, [EntityId; 3]) {
    let reader = principal(3);
    admit(home, reader, SCOPE, &[]);
    let seen = labelled(home, "seen", 1);
    on_entity(home, (1, false), reader, seen);
    (
        reader,
        [seen, labelled(home, "a", 1), labelled(home, "b", 1)],
    )
}

#[test]
fn a_relation_move_through_entities_never_seen_is_readopted_without_a_lag() {
    let home = home();
    let (reader, [_, a, b]) = beside_hidden(&home);
    let subscription = home.subscribe(MAIN, reader).unwrap();
    let sibling = subscription.share().unwrap();
    let wakes = woken(&subscription);
    let before = home.posture(MAIN, reader).unwrap();
    home.act(MAIN, |tx| tx.relate(OWNS, a, b)).unwrap();
    let now = home.posture(MAIN, reader).unwrap();
    assert_ne!(now, before, "the relation epoch moved");
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    let polled = subscription.poll().unwrap();
    assert_eq!((polled.changes.len(), polled.lagged), (0, 0));
    assert_eq!(polled.readopted, Some(now));
    assert_eq!(subscription.poll().unwrap().readopted, None, "drained");
    assert_eq!(
        sibling.poll().unwrap(),
        polled,
        "the other interest drains independently"
    );
}

#[test]
fn a_lag_beside_a_silent_readoption_drains_without_it_in_either_order() {
    for revoked_first in [true, false] {
        let home = home();
        let (reader, [seen, a, b]) = beside_hidden(&home);
        let subscription = home.subscribe(MAIN, reader).unwrap();
        let invalidations = home
            .subscribe_invalidations(MAIN, reader.into(), || {})
            .unwrap();
        let revoke = || {
            let grant = EntityId::new(TableId::new(93), 1, 0);
            home.act(MAIN, |tx| tx.revoke(GrantTarget::Entity(seen), grant))
                .unwrap();
        };
        let hide = || home.act(MAIN, |tx| tx.relate(OWNS, a, b)).unwrap();
        match revoked_first {
            true => {
                revoke();
                hide();
            }
            false => {
                hide();
                revoke();
            }
        }
        for watch in [subscription, invalidations] {
            let polled = watch.poll().unwrap();
            assert_eq!(polled.lagged, 1, "revoked first: {revoked_first}");
            assert_eq!(polled.readopted, None, "revoked first: {revoked_first}");
        }
    }
}

#[test]
fn one_revocation_rechecks_only_its_watch_and_wakes_all_remaining_interests() {
    let home = home();
    let reader = principal(3);
    let grant = admit(&home, reader, SCOPE, &[Ability::Read]);
    let others: Vec<_> = (10..1034)
        .map(|i| home.subscribe(MAIN, principal(i)).unwrap())
        .collect();
    let original = home.subscribe(MAIN, reader).unwrap();
    let siblings = [original.share().unwrap(), original.share().unwrap()];
    let wakes = siblings.each_ref().map(woken);
    drop(original);
    let before = home.live_posture_checks().unwrap();
    home.act(MAIN, |tx| tx.revoke(GrantTarget::Scope(SCOPE), grant))
        .unwrap();
    assert_eq!(home.live_posture_checks().unwrap() - before, 1);
    for (page, count) in siblings.into_iter().zip(wakes) {
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert_eq!(page.poll().unwrap().lagged, 1);
    }
    assert!(others.iter().all(|page| page.poll().unwrap().lagged == 0));
}

#[test]
fn moving_a_role_grant_rechecks_both_holders_and_nested_members() {
    let home = home();
    let (user, team, role, new, other) = (
        principal(1),
        principal(2),
        principal(3),
        principal(4),
        principal(5),
    );
    let grant = |who| {
        Grant::allow(
            principal(8),
            who,
            Rights::of(&[Ability::Read]),
            GrantTarget::Scope(SCOPE),
        )
    };
    home.act(MAIN, |tx| {
        tx.add_member(user, team)?;
        tx.add_member(team, role)?;
        tx.grant(&grant(role))
    })
    .unwrap();
    let pages = [user, team, role, new, other].map(|p| home.subscribe(MAIN, p).unwrap());
    let wakes = pages.each_ref().map(woken);
    let start = home.live_posture_checks().unwrap();
    home.act(MAIN, |tx| tx.grant(&grant(new))).unwrap();
    assert_eq!(home.live_posture_checks().unwrap() - start, 4);
    assert_eq!(
        wakes.each_ref().map(|n| n.load(Ordering::SeqCst)),
        [1, 1, 1, 1, 0]
    );
    assert_eq!(
        pages.each_ref().map(|p| p.poll().unwrap().lagged),
        [1, 1, 1, 1, 0]
    );
    home.act(MAIN, |tx| tx.remove_member(team, role)).unwrap();
    assert_eq!(home.live_posture_checks().unwrap() - start, 9);
    assert_eq!(
        wakes.each_ref().map(|n| n.load(Ordering::SeqCst)),
        [2, 2, 1, 1, 0]
    );
}

#[test]
fn a_window_crossed_during_an_unrelated_authority_commit_still_wakes() {
    let time = clock();
    let home = open(&RamDisk::new(), schema(), &time);
    let reader = principal(1);
    let grant = Grant::allow(
        principal(4),
        reader,
        Rights::of(&[Ability::Read]),
        GrantTarget::Scope(SCOPE),
    )
    .expiring_at(Timestamp::from_unix_micros(1_000_001));
    home.act(MAIN, |tx| tx.grant(&grant)).unwrap();
    let page = home.subscribe(MAIN, reader).unwrap();
    let wakes = woken(&page);
    time.advance(Duration::from_micros(1)).unwrap();
    home.act(MAIN, |tx| tx.set_principal(principal(9), true))
        .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert_eq!(page.poll().unwrap().lagged, 1);
}
