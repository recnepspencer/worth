use super::*;
use worth_relational::Polled;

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
    assert_eq!(changed[0].rows.len(), 1);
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
    let born = home
        .act(MAIN, |tx| {
            let node = tx.create(NODE, 0, SCOPE)?;
            tx.put(node, NOTE, vec![Value::text("unlabelled")])?;
            Ok(node)
        })
        .unwrap()
        .0;
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "a born row may enter its view"
    );
    let (told, _) = told(&subscription);
    assert_eq!(told[0].rows.len(), 1);
    assert_eq!(told[0].rows[0].entity(), born);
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
