use super::*;
use worth_home::Polled;

#[test]
fn sharing_the_release_fence_never_shares_a_window_or_its_missed_count() {
    let (home, node) = world();
    let (labels, label_wakes) = watching(&home, READER, LABEL);
    let notes = labels.share().unwrap();
    notes
        .narrow(WatchFootprint::new().with(NODE, NOTE))
        .unwrap();
    let note_wakes = woken(&notes);
    let (standalone, _) = watching(&home, READER, NOTE);
    // The first interest falls behind without a single note edit.
    for rank in 2..90 {
        home.act(MAIN, |tx| {
            tx.put(node, LABEL, vec![Value::text("label"), Value::Int(rank)])
        })
        .unwrap();
    }
    assert_eq!(note_wakes.load(Ordering::SeqCst), 0);
    assert_eq!(notes.poll().unwrap(), Polled::default());
    assert!(labels.poll().unwrap().lagged > 0);
    assert_eq!(label_wakes.load(Ordering::SeqCst), 1);
    // A single commit touches both aspects on the very same entity.
    home.act(MAIN, |tx| {
        tx.put(node, LABEL, vec![Value::text("new"), Value::Int(12)])?;
        tx.put(node, NOTE, vec![Value::text("visible")])
    })
    .unwrap();
    assert_eq!(notes.poll().unwrap(), standalone.poll().unwrap());
    assert_eq!(label_wakes.load(Ordering::SeqCst), 2);
    let Polled {
        changes: changed,
        lagged: missed,
        ..
    } = labels.poll().unwrap();
    assert_eq!((changed.len(), missed), (1, 0));
    drop(labels);
    home.act(MAIN, |tx| {
        tx.put(node, LABEL, vec![Value::text("retired"), Value::Int(3)])
    })
    .unwrap();
    assert_eq!(notes.poll().unwrap(), Polled::default());
    assert_eq!(note_wakes.load(Ordering::SeqCst), 1);
}

#[test]
fn a_failed_disclosure_only_lags_interests_that_would_have_judged_it() {
    let home = open(
        &RamDisk::new(),
        schema_under(RebacPolicy::new().with_traversal_budget(0)),
        &clock(),
    );
    admit(&home, principal(READER), SCOPE, &[Ability::Read]);
    let node = labelled(&home, "watched", 1);
    let (labels, wakes) = watching(&home, READER, LABEL);
    let notes = labels.share().unwrap();
    notes
        .narrow(WatchFootprint::new().with(NODE, NOTE))
        .unwrap();
    home.act(MAIN, |tx| tx.put(node, NOTE, vec![Value::text("unknown")]))
        .unwrap();
    assert_eq!(
        notes.poll().unwrap(),
        Polled {
            lagged: 1,
            disclosure_changed: true,
            ..Polled::default()
        }
    );
    assert_eq!(labels.poll().unwrap(), Polled::default());
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    drop(notes);
    home.act(MAIN, |tx| tx.put(node, NOTE, vec![Value::text("removed")]))
        .unwrap();
    assert_eq!(labels.poll().unwrap(), Polled::default());
}

#[test]
fn a_row_born_by_a_commit_is_told_whatever_aspects_it_holds() {
    let (home, _) = world();
    let (subscription, wakes) = watching(&home, READER, LABEL);
    let presence = subscription.share().unwrap();
    presence.narrow(WatchFootprint::new().table(NODE)).unwrap();
    home.act(MAIN, |tx| {
        let node = tx.create(NODE, 0, SCOPE)?;
        tx.put(node, NOTE, vec![Value::text("unlabelled")])
    })
    .unwrap();
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "a born row may enter its view"
    );
    let (told, _) = told(&subscription);
    assert_eq!(told.len(), 1);
    assert_eq!(presence.poll().unwrap().changes, told);
    home.act(MAIN, |tx| {
        label(tx, "labelled", 3);
        Ok(())
    })
    .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
}

#[test]
fn shared_equalities_route_both_sides_of_a_move_and_retire_independently() {
    let (home, node) = indexed(RebacPolicy::new());
    let first = home.subscribe(MAIN, principal(READER)).unwrap();
    first.narrow(by_label(1)).unwrap();
    let second = first.share().unwrap();
    second.narrow(by_label(2)).unwrap();
    let (a, b) = (woken(&first), woken(&second));
    let edit = |aspect, value| {
        home.act(MAIN, |tx| tx.put(node, aspect, vec![Value::Int(value)]))
            .unwrap();
    };
    edit(NOTE, 8);
    assert_eq!((a.load(Ordering::SeqCst), b.load(Ordering::SeqCst)), (1, 0));
    assert_eq!(first.poll().unwrap().changes.len(), 1);
    assert_eq!(second.poll().unwrap(), Polled::default());
    edit(LABEL, 2);
    assert_eq!(first.poll().unwrap().changes.len(), 1);
    assert_eq!(second.poll().unwrap().changes.len(), 1);
    drop(first);
    edit(NOTE, 9);
    assert_eq!(second.poll().unwrap().changes.len(), 1);
    assert_eq!((a.load(Ordering::SeqCst), b.load(Ordering::SeqCst)), (2, 2));
}

#[test]
fn a_polled_watch_rekeys_all_siblings_while_an_idle_peer_keeps_fallback() {
    use std::time::Duration;
    use worth_authz::{Grant, Rights};
    use worth_id::TableId;
    use worth_value::Timestamp;

    let time = clock();
    let (home, node) = indexed_at(RebacPolicy::new(), &time);
    let reader = principal(READER);
    // A second grant expires. Read remains granted, so a broad fallback
    // is observable even though code 2 is a certain nonmatch.
    let grant = Grant::allow(
        EntityId::new(TableId::new(91), 77, 0),
        reader,
        Rights::of(&[Ability::Read]),
        GrantTarget::Scope(SCOPE),
    )
    .expiring_at(Timestamp::from_unix_micros(2_000_000));
    home.act(MAIN, |tx| tx.grant(&grant)).unwrap();
    let first = home.subscribe(MAIN, reader).unwrap();
    let sibling = first.share().unwrap();
    let idle = home.subscribe(MAIN, reader).unwrap();
    for page in [&first, &sibling, &idle] {
        page.narrow(by_label(2)).unwrap();
    }
    let calls = [&first, &sibling, &idle].map(woken);
    time.advance(Duration::from_secs(2)).unwrap();
    assert_eq!(first.poll().unwrap().lagged, 1);
    home.act(MAIN, |tx| tx.put(node, NOTE, vec![Value::Int(7)]))
        .unwrap();
    assert_eq!(
        calls.each_ref().map(|c| c.load(Ordering::SeqCst)),
        [0, 0, 1]
    );
    assert_eq!(first.poll().unwrap(), Polled::default());
    assert_eq!(sibling.poll().unwrap().lagged, 1);
    assert_eq!(idle.poll().unwrap().lagged, 1);
    home.act(MAIN, |tx| tx.put(node, LABEL, vec![Value::Int(2)]))
        .unwrap();
    assert_eq!(
        calls.each_ref().map(|c| c.load(Ordering::SeqCst)),
        [1, 1, 2]
    );
}

#[test]
fn an_uncertain_row_and_a_hit_in_one_commit_share_one_delivery() {
    let (home, node) = indexed(RebacPolicy::new());
    let (missing, hit) = home
        .act(MAIN, |tx| {
            let other = tx.create(NODE, 0, SCOPE)?;
            if other < node {
                Ok((other, node))
            } else {
                tx.remove(node, LABEL)?;
                tx.put(other, LABEL, vec![Value::Int(1)])?;
                Ok((node, other))
            }
        })
        .unwrap()
        .0;
    let ordinary = home.subscribe(MAIN, principal(READER)).unwrap();
    let first = home.subscribe(MAIN, principal(READER)).unwrap();
    let second = first.share().unwrap();
    first.narrow(by_label(1)).unwrap();
    second.narrow(by_label(2)).unwrap();
    home.act(MAIN, |tx| {
        tx.put(missing, NOTE, vec![Value::Int(4)])?;
        tx.put(hit, NOTE, vec![Value::Int(5)])
    })
    .unwrap();
    for page in [&ordinary, &first, &second] {
        let poll = page.poll().unwrap();
        assert_eq!((poll.changes.len(), poll.lagged), (1, 0));
    }
}

#[test]
fn a_targeted_grant_rekeys_every_sibling_before_any_poll() {
    let (home, node) = indexed(RebacPolicy::new());
    let first = home.subscribe(MAIN, principal(READER)).unwrap();
    let sibling = first.share().unwrap();
    for page in [&first, &sibling] {
        page.narrow(by_label(2)).unwrap();
    }
    let calls = [&first, &sibling].map(woken);
    admit(
        &home,
        principal(READER),
        SCOPE,
        &[Ability::Read, Ability::ReadSensitive],
    );
    assert_eq!(calls.each_ref().map(|n| n.load(Ordering::SeqCst)), [1, 1]);
    home.act(MAIN, |tx| tx.put(node, NOTE, vec![Value::Int(7)]))
        .unwrap();
    assert_eq!(
        calls.each_ref().map(|n| n.load(Ordering::SeqCst)),
        [1, 1],
        "nonmatch stays silent"
    );
    for page in [&first, &sibling] {
        assert_eq!(page.poll().unwrap().lagged, 1);
    }
    home.act(MAIN, |tx| tx.put(node, LABEL, vec![Value::Int(2)]))
        .unwrap();
    for page in [&first, &sibling] {
        assert_eq!(page.poll().unwrap().changes.len(), 1);
    }
}

#[test]
fn an_exhausted_inheritance_walk_widens_its_position_and_leaves_the_next_edit_exact() {
    let policy = RebacPolicy::new()
        .inherit_through(RelationKind::new(1))
        .with_traversal_budget(2);
    let (home, clear) = indexed(policy);
    let uncertain = home
        .act(MAIN, |tx| {
            let child = tx.create(NODE, 0, SCOPE)?;
            let parent = tx.create(NODE, 0, SCOPE)?;
            let root = tx.create(NODE, 0, SCOPE)?;
            tx.relate(1, child, parent)?;
            tx.relate(1, parent, root)?;
            tx.put(child, LABEL, vec![Value::Int(2)])?;
            Ok(child)
        })
        .unwrap()
        .0;
    let pages = [1, 2, 3].map(|key| {
        let page = home.subscribe(MAIN, principal(READER)).unwrap();
        page.narrow(by_label(key)).unwrap();
        page
    });
    let meter = home.dispatch_meter();
    let before = meter.snapshot();
    home.act(MAIN, |tx| tx.put(uncertain, NOTE, vec![Value::Int(9)]))
        .unwrap();
    let after = meter.snapshot();
    assert_eq!(after.widened - before.widened, 3);
    for page in &pages {
        assert_eq!(page.poll().unwrap().lagged, 1);
    }
    home.act(MAIN, |tx| tx.put(clear, NOTE, vec![Value::Int(7)]))
        .unwrap();
    assert_eq!(meter.snapshot().judged - after.judged, 1);
    assert_eq!(
        pages.map(|page| page.poll().unwrap().changes.len()),
        [1, 0, 0]
    );
}

/// Neither row holds its table's key, so both selectors are uncertain. Only
/// the second table's edit is to an aspect the footprint watches.
#[test]
fn an_uncertain_row_of_every_watched_table_is_judged_in_one_commit() {
    const CODE: worth_id::SchemaAspectId = worth_id::SchemaAspectId::new(61);
    const REMARK: worth_id::SchemaAspectId = worth_id::SchemaAspectId::new(62);
    let open_field = |aspect, table| AspectDecl::field(aspect, table, FieldPolicy::Open);
    let ordered = |aspect| IndexDecl::Ordered { aspect, field: 0 };
    let schema = Schema::builder()
        .table(NODE)
        .table(OTHER)
        .aspect(open_field(LABEL, NODE))
        .aspect(open_field(NOTE, NODE))
        .aspect(open_field(CODE, OTHER))
        .aspect(open_field(REMARK, OTHER))
        .index(ordered(LABEL))
        .index(ordered(CODE))
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    admit(&home, principal(READER), SCOPE, &[Ability::Read]);
    let (node, other) = home
        .act(MAIN, |tx| {
            Ok((tx.create(NODE, 0, SCOPE)?, tx.create(OTHER, 0, SCOPE)?))
        })
        .unwrap()
        .0;
    let keyed = |aspect| worth_relational::Selector::Keys {
        aspect,
        field: 0,
        ranges: vec![worth_value::KeyRange::of(&(Value::Int(1)..=Value::Int(1))).unwrap()],
    };
    let page = home.subscribe(MAIN, principal(READER)).unwrap();
    page.narrow(
        WatchFootprint::new()
            .with(NODE, LABEL)
            .with(OTHER, CODE)
            .with(OTHER, REMARK)
            .select(NODE, keyed(LABEL))
            .select(OTHER, keyed(CODE)),
    )
    .unwrap();
    let wakes = woken(&page);
    home.act(MAIN, |tx| {
        tx.put(node, NOTE, vec![Value::Int(4)])?;
        tx.put(other, REMARK, vec![Value::Int(5)])
    })
    .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    let poll = page.poll().unwrap();
    assert_eq!((poll.changes.len(), poll.lagged), (1, 0));
}
