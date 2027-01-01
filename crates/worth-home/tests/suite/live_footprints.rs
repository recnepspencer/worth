//! A subscription narrowed to a footprint is told only of commits that
//! change what it watches, and then only what its audience observes: a
//! commit touching only other aspects or tables never wakes it, a change
//! to a watched field the audience may not read stays untold, a row born
//! by a commit is told whatever aspects it holds, and a revocation wakes it
//! whatever it watches. A commit creating or deleting only rows of tables it
//! does not watch never reaches its disclosure at all.

mod interrupts;
mod records;
mod rereading;
mod shared;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_authz::{Ability, FieldPolicy, GrantTarget, RebacPolicy, RelationKind};
use worth_home::{Home, Subscription};
use worth_id::EntityId;
use worth_relational::{AspectDecl, IndexDecl, RelationDecl, Schema, WatchFootprint, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::fixture::{
    admit, clock, home, label, labelled, open, principal, schema_under, told, GUARDED, LABEL, NODE,
    NOTE, OTHER, SCOPE,
};

/// Reads every open field on `SCOPE`.
const READER: u64 = 30;
/// Also reads sensitive fields on `SCOPE`.
const SENSITIVE_READER: u64 = 31;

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

/// A home with both readers admitted and one labelled node.
fn world() -> (Home, EntityId) {
    let home = home();
    admit(&home, principal(READER), SCOPE, &[Ability::Read]);
    admit(
        &home,
        principal(SENSITIVE_READER),
        SCOPE,
        &[Ability::Read, Ability::ReadSensitive],
    );
    let node = labelled(&home, "watched", 1);
    (home, node)
}

/// A subscription of `reader` watching `aspect` of nodes, with its wakes.
fn watching(
    home: &Home,
    reader: u64,
    aspect: worth_id::SchemaAspectId,
) -> (Subscription, Arc<AtomicUsize>) {
    let subscription = home.subscribe(MAIN, principal(reader)).unwrap();
    subscription
        .narrow(WatchFootprint::new().with(NODE, aspect))
        .unwrap();
    let wakes = woken(&subscription);
    (subscription, wakes)
}

#[test]
fn commits_to_unwatched_aspects_and_tables_never_wake_a_footprint() {
    let (home, node) = world();
    let (narrowed, wakes) = watching(&home, READER, LABEL);
    let whole = home.subscribe(MAIN, principal(READER)).unwrap();
    let whole_wakes = woken(&whole);
    for at in 0..50_i64 {
        home.act(MAIN, |tx| {
            tx.put(node, NOTE, vec![Value::text(format!("n{at}"))])
        })
        .unwrap();
        home.act(MAIN, |tx| {
            tx.create(OTHER, 0, SCOPE)?;
            Ok(())
        })
        .unwrap();
        told(&whole);
    }
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        0,
        "no unwatched commit wakes it"
    );
    assert_eq!(told(&narrowed), (Vec::new(), 0), "nor is queued");
    assert!(
        whole_wakes.load(Ordering::SeqCst) > 0,
        "the same commits wake a subscription watching everything"
    );
    home.act(MAIN, |tx| {
        tx.put(node, LABEL, vec![Value::text("moved"), Value::Int(2)])
    })
    .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "a watched change wakes it");
    let (told, missed) = told(&narrowed);
    assert_eq!((told.len(), missed), (1, 0));
}

/// The wakes of `reader`'s subscription watching `GUARDED` when only its
/// sensitive field moves to `sensitive`.
fn guarded_wakes(reader: u64, sensitive: i64) -> usize {
    let (home, node) = world();
    home.act(MAIN, |tx| {
        tx.put(node, GUARDED, vec![Value::Int(50), Value::Int(1)])
    })
    .unwrap();
    let (subscription, wakes) = watching(&home, reader, GUARDED);
    home.act(MAIN, |tx| {
        tx.put(node, GUARDED, vec![Value::Int(sensitive), Value::Int(1)])
    })
    .unwrap();
    let (told, missed) = told(&subscription);
    assert_eq!(missed, 0);
    assert_eq!(told.len(), wakes.load(Ordering::SeqCst));
    told.len()
}

#[test]
fn a_watched_field_the_audience_may_not_read_never_wakes_it() {
    assert_eq!(
        (guarded_wakes(READER, 60), guarded_wakes(READER, 50)),
        (0, 0),
        "an edit to the withheld field is indistinguishable from none"
    );
    assert_eq!(
        guarded_wakes(SENSITIVE_READER, 60),
        1,
        "a reader of the field is told"
    );
}

#[test]
fn a_revocation_wakes_a_footprint_whatever_it_watches() {
    let home = home();
    let reader = principal(READER);
    let grant = admit(&home, reader, SCOPE, &[Ability::Read]);
    labelled(&home, "watched", 1);
    let (subscription, wakes) = watching(&home, READER, LABEL);
    home.act(MAIN, |tx| tx.revoke(GrantTarget::Scope(SCOPE), grant))
        .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "woken by the revocation");
    let (told, missed) = told(&subscription);
    assert!(told.is_empty());
    assert_eq!(missed, 1, "resynchronizes under the new authority");
}

#[test]
fn creating_or_deleting_only_unwatched_rows_reaches_no_disclosure() {
    // A traversal budget of nothing leaves every disclosure to the reader
    // undecidable, so a commit that reaches its release fence lags it.
    let policy = RebacPolicy::new().with_traversal_budget(0);
    let home = open(&RamDisk::new(), schema_under(policy), &clock());
    admit(&home, principal(READER), SCOPE, &[Ability::Read]);
    let node = labelled(&home, "watched", 1);
    let (narrowed, wakes) = watching(&home, READER, LABEL);
    let whole = home.subscribe(MAIN, principal(READER)).unwrap();
    let other = (home.act(MAIN, |tx| tx.create(OTHER, 0, SCOPE))).unwrap().0;
    home.act(MAIN, |tx| tx.delete(other)).unwrap();
    assert_eq!(
        told(&whole),
        (Vec::new(), 2),
        "both commits reach an unnarrowed fence"
    );
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    assert_eq!(
        told(&narrowed),
        (Vec::new(), 0),
        "neither reaches the footprint's"
    );
    home.act(MAIN, |tx| tx.delete(node)).unwrap();
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "a watched row's removal does"
    );
    assert_eq!(told(&narrowed), (Vec::new(), 1));
}

/// The rows `reader` is told changed, watching `LABEL` and `GUARDED`,
/// across a commit run that creates rows of another table, edits the
/// watched node's unwatched field and then its withheld field only, and
/// labels one new node; at most
/// `limit` of them.
fn changed_rows(reader: u64, limit: usize) -> Option<Vec<EntityId>> {
    let (home, node) = world();
    home.act(MAIN, |tx| {
        tx.put(node, GUARDED, vec![Value::Int(50), Value::Int(1)])
    })
    .unwrap();
    let from = home.view(MAIN, principal(reader), None).unwrap();
    for at in 0..20 {
        home.act(MAIN, |tx| {
            tx.create(OTHER, 0, SCOPE)?;
            tx.put(node, NOTE, vec![Value::text(format!("n{at}"))])
        })
        .unwrap();
    }
    home.act(MAIN, |tx| {
        tx.put(node, GUARDED, vec![Value::Int(60), Value::Int(1)])
    })
    .unwrap();
    let born = labelled(&home, "born", 2);
    let now = home.view(MAIN, principal(reader), None).unwrap();
    let footprint = WatchFootprint::new().with(NODE, LABEL).with(NODE, GUARDED);
    let changed = now.changed_rows_within(&from, &footprint, limit).unwrap();
    if let Some(rows) = &changed {
        assert!(rows.contains(&born));
    }
    changed
}

#[test]
fn a_bounded_diff_counts_only_watched_rows_its_audience_sees_change() {
    let (_, node) = world();
    let told = changed_rows(READER, 1).expect("one row changed as it sees");
    assert_eq!(
        told.len(),
        1,
        "other rows and the withheld edit never count"
    );
    assert!(!told.contains(&node));
    assert_eq!(
        changed_rows(SENSITIVE_READER, 1),
        None,
        "a reader of the field sees two rows change"
    );
    assert_eq!(
        changed_rows(SENSITIVE_READER, 2).map(|rows| rows.len()),
        Some(2)
    );
}

fn indexed(policy: RebacPolicy) -> (Home, EntityId) {
    indexed_at(policy, &clock())
}

fn indexed_at(policy: RebacPolicy, time: &Arc<worth_value::ManualClock>) -> (Home, EntityId) {
    let schema = Schema::builder()
        .table(NODE)
        .table(OTHER)
        .relation(RelationDecl::new(1, NODE, NODE))
        .aspect(AspectDecl::field(LABEL, NODE, FieldPolicy::Open))
        .aspect(AspectDecl::field(NOTE, NODE, FieldPolicy::Open))
        .index(IndexDecl::Ordered {
            aspect: LABEL,
            field: 0,
        })
        .policy(policy)
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, time);
    admit(&home, principal(READER), SCOPE, &[Ability::Read]);
    let node = home
        .act(MAIN, |tx| {
            let node = tx.create(NODE, 0, SCOPE)?;
            tx.put(node, LABEL, vec![Value::Int(1)])?;
            Ok(node)
        })
        .unwrap()
        .0;
    (home, node)
}

fn by_label(key: i64) -> WatchFootprint {
    WatchFootprint::new()
        .with(NODE, LABEL)
        .with(NODE, NOTE)
        .select(
            NODE,
            worth_relational::Selector::Keys {
                aspect: LABEL,
                field: 0,
                ranges: vec![
                    worth_value::KeyRange::of(&(Value::Int(key)..=Value::Int(key))).unwrap(),
                ],
            },
        )
}

/// If the fence cannot decide access, a guessed value must not decide
/// whether a reader sees lag. Both subscriptions must resynchronize.
#[test]
fn undecidable_disclosure_lags_matching_and_nonmatching_keys_alike() {
    let (home, node) = indexed(RebacPolicy::new().with_traversal_budget(0));
    let pages = [1, 2].map(|key| {
        let watch = home.subscribe(MAIN, principal(READER)).unwrap();
        watch.narrow(by_label(key)).unwrap();
        let wakes = woken(&watch);
        (watch, wakes)
    });
    home.act(MAIN, |tx| tx.put(node, NOTE, vec![Value::Int(9)]))
        .unwrap();
    for (page, wakes) in pages {
        let poll = page.poll().unwrap();
        assert_eq!(poll.lagged, 1);
        assert!(poll.changes.is_empty() && poll.readopted.is_none());
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn a_hidden_relation_in_the_same_commit_cannot_reveal_itself_by_a_nonmatch_wake() {
    let (home, visible) = indexed(RebacPolicy::new().inherit_through(RelationKind::new(1)));
    let (a, b) = home
        .act(MAIN, |tx| {
            let hidden = worth_id::ScopeKey::__from_raw_storage(2);
            Ok((tx.create(NODE, 0, hidden)?, tx.create(NODE, 0, hidden)?))
        })
        .unwrap()
        .0;
    let page = home.subscribe(MAIN, principal(READER)).unwrap();
    page.narrow(by_label(2)).unwrap();
    let wakes = woken(&page);
    for value in [1, 2] {
        home.act(MAIN, |tx| {
            if value == 2 {
                tx.relate(1, a, b)?;
            }
            tx.put(visible, NOTE, vec![Value::Int(value)])
        })
        .unwrap();
        let poll = page.poll().unwrap();
        assert_eq!(poll.readopted.is_some(), value == 2);
        assert_eq!(
            (
                poll.changes.len(),
                poll.lagged,
                wakes.load(Ordering::SeqCst)
            ),
            (0, 0, 0)
        );
    }
}

#[test]
fn renarrowing_replaces_the_old_key_and_keeps_another_table_whole() {
    let (home, node) = indexed(RebacPolicy::new());
    let page = home.subscribe(MAIN, principal(READER)).unwrap();
    let write = |v| {
        home.act(MAIN, |tx| tx.put(node, NOTE, vec![Value::Int(v)]))
            .unwrap()
    };
    page.narrow(by_label(1)).unwrap();
    write(1);
    assert_eq!(told(&page).0.len(), 1);
    page.narrow(by_label(2)).unwrap();
    write(2);
    assert_eq!(told(&page), (Vec::new(), 0));
    page.narrow(by_label(2).table(OTHER)).unwrap();
    home.act(MAIN, |tx| tx.create(OTHER, 0, SCOPE)).unwrap();
    assert_eq!(told(&page).0.len(), 1);
    write(3);
    assert_eq!(told(&page), (Vec::new(), 0), "still outside its keys");
}

#[test]
fn an_absent_indexed_cell_keeps_the_other_watched_aspects_in_the_fence() {
    let (home, node) = indexed(RebacPolicy::new());
    home.act(MAIN, |tx| tx.remove(node, LABEL)).unwrap();
    let page = home.subscribe(MAIN, principal(READER)).unwrap();
    page.narrow(by_label(3)).unwrap();
    let wakes = woken(&page);
    for rank in [1, 2] {
        home.act(MAIN, |tx| tx.put(node, NOTE, vec![Value::Int(rank)]))
            .unwrap();
    }
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    let (changes, lagged) = told(&page);
    assert_eq!((changes.len(), lagged), (2, 0));
}

#[test]
fn a_selector_cannot_hide_an_independent_point_or_posting() {
    use super::fixture::READINGS;
    use super::formal_vectors::live_vector;
    use worth_relational::{FieldSelection, PageRoutes, Selector};

    let (home, row) = world();
    let reader = principal(READER);
    let end = labelled(&home, "endpoint", 2);
    let view = home.view(MAIN, reader, None).unwrap();
    let range = worth_value::KeyRange::of(&(Value::Int(9)..=Value::Int(9))).unwrap();
    let selected = WatchFootprint::new().with(NODE, LABEL).select(
        NODE,
        Selector::Keys {
            aspect: LABEL,
            field: 1,
            ranges: vec![range],
        },
    );
    let point = selected.clone().row(&view, row, FieldSelection::Whole);
    let mut page = PageRoutes::recording(&WatchFootprint::new().with(NODE, READINGS));
    page.posting(READINGS, end);
    let joined = page.watch(&view, selected.clone(), false).unwrap();
    let subs = [
        selected.union(&point),
        joined,
        selected.with(NODE, READINGS),
    ]
    .map(|fp| {
        let sub = home.subscribe(MAIN, reader).unwrap();
        sub.narrow(fp).unwrap();
        sub
    });
    // The selector misses on both heads. Only the two independent reads
    // need this edit. Keep the selector field unchanged.
    home.act(MAIN, |tx| {
        tx.put(row, READINGS, vec![Value::Entity(end), Value::Int(0)])
    })
    .unwrap();
    let actual = subs.map(|s| {
        let (changes, lag) = told(&s);
        assert_eq!(lag, 0);
        changes.len() as u64
    });
    assert_eq!(actual, live_vector("dynamicVector")[17..]);
}
