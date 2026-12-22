//! A change to a field the audience may not read is not observable through
//! history or live subscriptions: twin homes that differ only in such a
//! change answer `diff_from`, `why_changed` and a range subscription alike.

use std::ops::ControlFlow;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_authz::Ability;
use worth_home::Home;
use worth_id::{CommitId, EntityId};
use worth_relational::{RowDiff, WatchFootprint, MAIN};
use worth_value::Value;

use super::fixture::{admit, home, label, principal, told, GUARDED, NODE, SCOPE};

/// Reads the open field of `GUARDED` but not its sensitive one.
const READER: u64 = 20;
/// Reads both fields of `GUARDED`.
const SENSITIVE_READER: u64 = 21;

fn guarded(sensitive: i64, open: i64) -> Vec<Value> {
    vec![Value::Int(sensitive), Value::Int(open)]
}

/// A home whose node holds `GUARDED = [50, 1]`, readable by both readers;
/// answers the node and the commit that wrote it.
fn twin() -> (Home, EntityId, CommitId) {
    let home = home();
    admit(&home, principal(READER), SCOPE, &[Ability::Read]);
    admit(
        &home,
        principal(SENSITIVE_READER),
        SCOPE,
        &[Ability::Read, Ability::ReadSensitive],
    );
    let node = home
        .act(MAIN, |tx| {
            let node = tx.create(NODE, 0, SCOPE)?;
            tx.put(node, GUARDED, guarded(50, 1))?;
            Ok(node)
        })
        .unwrap()
        .0;
    let written = home.branch(MAIN).unwrap().head();
    (home, node, written)
}

/// In one commit: `GUARDED` set to `[sensitive, 1]` and a new labelled node.
fn commit_with(home: &Home, node: EntityId, sensitive: i64) {
    home.act(MAIN, |tx| {
        tx.put(node, GUARDED, guarded(sensitive, 1))?;
        label(tx, "other", 1);
        Ok(())
    })
    .unwrap();
}

fn diff(home: &Home, reader: u64, from: CommitId) -> Vec<RowDiff> {
    let from = home.view(MAIN, principal(reader), Some(from)).unwrap();
    home.view(MAIN, principal(reader), None)
        .unwrap()
        .diff_from(&from)
        .unwrap()
}

#[test]
fn a_change_to_a_withheld_field_is_not_in_a_diff() {
    let (changed, node, from) = twin();
    commit_with(&changed, node, 60);
    let (unchanged, twin_node, twin_from) = twin();
    commit_with(&unchanged, twin_node, 50);
    let (seen, twin_seen) = (
        diff(&changed, READER, from),
        diff(&unchanged, READER, twin_from),
    );
    assert_eq!(seen, twin_seen, "the reader cannot tell the twins apart");
    assert!(seen.iter().all(|row| row.entity != node));
    assert!(
        diff(&changed, SENSITIVE_READER, from)
            .iter()
            .any(|row| row.entity == node && row.aspect == GUARDED),
        "a reader of the field sees the change"
    );
}

#[test]
fn a_commit_changing_only_a_withheld_field_is_not_why_a_row_changed() {
    let (changed, node, written) = twin();
    commit_with(&changed, node, 60);
    let (unchanged, twin_node, twin_written) = twin();
    commit_with(&unchanged, twin_node, 50);
    let why = |home: &Home, reader, node| {
        home.view(MAIN, principal(reader), None)
            .unwrap()
            .why_changed(node, GUARDED, 10)
            .unwrap()
    };
    assert_eq!(why(&changed, READER, node), vec![written]);
    assert_eq!(why(&unchanged, READER, twin_node), vec![twin_written]);
    let changing = changed.branch(MAIN).unwrap().head();
    assert_eq!(
        why(&changed, SENSITIVE_READER, node),
        vec![changing, written],
        "a reader of the field sees the commit that changed it"
    );
}

/// Wakes of a subscription to `GUARDED`'s sensitive field in `100..=200`
/// after the node moves from `[50, 1]` to `[sensitive, 2]`.
fn range_wakes(reader: u64, sensitive: i64) -> usize {
    let (home, node, _) = twin();
    let subscription = home
        .subscribe_range(MAIN, principal(reader), GUARDED, 0, (100, 200))
        .unwrap();
    let wakes = Arc::new(AtomicUsize::new(0));
    let seen = wakes.clone();
    subscription
        .on_dirty(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    home.act(MAIN, |tx| tx.put(node, GUARDED, guarded(sensitive, 2)))
        .unwrap();
    let (delivered, _) = told(&subscription);
    assert_eq!(delivered.len(), wakes.load(Ordering::SeqCst));
    delivered.len()
}

#[test]
fn a_range_on_a_withheld_field_never_wakes_its_subscriber() {
    assert_eq!(
        (range_wakes(READER, 150), range_wakes(READER, 60)),
        (0, 0),
        "the reader cannot tell 150 from 60 by its wakes"
    );
    assert_eq!(
        (
            range_wakes(SENSITIVE_READER, 150),
            range_wakes(SENSITIVE_READER, 60)
        ),
        (1, 0),
        "a reader of the field wakes when it enters the range"
    );
}

/// Answers `diff_from_within` of `READER` with `limit` after one visible
/// write and `hidden` writes to rows in a scope the reader may not see.
fn bounded_diff(hidden: usize, limit: usize) -> (bool, Vec<RowDiff>) {
    let (home, node, from) = twin();
    home.act(MAIN, |tx| {
        tx.put(node, GUARDED, guarded(50, 7))?;
        for _ in 0..hidden {
            let unseen = tx.create(
                NODE,
                0,
                worth_id::ScopeKey::__from_raw_storage(SCOPE.get() + 1),
            )?;
            tx.put(unseen, GUARDED, guarded(1, 1))?;
        }
        Ok(())
    })
    .unwrap();
    let (mut seen, from) = (Vec::new(), home.view(MAIN, principal(READER), Some(from)));
    let within = home
        .view(MAIN, principal(READER), None)
        .unwrap()
        .diff_from_within(&from.unwrap(), None, limit, &mut |diff| {
            seen.push(diff);
            Ok(())
        })
        .unwrap();
    (within, seen)
}

#[test]
fn hidden_write_volume_never_crosses_a_diff_bound() {
    let quiet = bounded_diff(0, 1);
    assert!(quiet.0, "one disclosed diff fits a bound of one");
    assert_eq!(quiet.1.len(), 1);
    assert_eq!(
        bounded_diff(64, 1),
        quiet,
        "rows the reader may not see never count toward the bound"
    );
    assert_eq!(
        bounded_diff(64, 0),
        (false, Vec::new()),
        "a disclosed diff past the bound refuses before visiting"
    );
}

/// The pages of `READER`'s diff after five visible nodes and `hidden` ones
/// it may not see, the entities they name, and the whole diff.
type Pages = (Vec<Vec<RowDiff>>, Vec<Vec<EntityId>>, Vec<RowDiff>);

fn paged(hidden: usize, page: usize, stop_after: usize) -> Pages {
    let (home, _, from) = twin();
    home.act(MAIN, |tx| {
        for at in 0..5 {
            let node = tx.create(NODE, 0, SCOPE)?;
            tx.put(node, GUARDED, guarded(50, at))?;
        }
        for _ in 0..hidden {
            let elsewhere = worth_id::ScopeKey::__from_raw_storage(SCOPE.get() + 1);
            let unseen = tx.create(NODE, 0, elsewhere)?;
            tx.put(unseen, GUARDED, guarded(1, 1))?;
        }
        Ok(())
    })
    .unwrap();
    let from = home.view(MAIN, principal(READER), Some(from)).unwrap();
    let to = home.view(MAIN, principal(READER), None).unwrap();
    let turn = |seen: usize| match seen < stop_after {
        true => ControlFlow::Continue(()),
        false => ControlFlow::Break(()),
    };
    let (mut rows, mut entities) = (Vec::new(), Vec::new());
    to.diff_pages(&from, None, page, |diffs| {
        rows.push(diffs);
        Ok::<_, worth_relational::Error>(turn(rows.len()))
    })
    .unwrap();
    let watched = WatchFootprint::new().with(NODE, GUARDED);
    to.changed_row_pages(&from, &watched, page, |ids| {
        entities.push(ids);
        Ok::<_, worth_relational::Error>(turn(entities.len()))
    })
    .unwrap();
    (rows, entities, to.diff_from(&from).unwrap())
}

#[test]
fn pages_of_any_size_concatenate_to_the_whole_diff_and_never_show_hidden_writes() {
    for page in 1..=16 {
        let (rows, entities, whole) = paged(0, page, usize::MAX);
        assert_eq!(whole.len(), 15, "three aspect rows per node");
        assert_eq!(rows.concat(), whole, "pages of {page}");
        let full = |sizes: &[usize]| sizes.iter().rev().skip(1).all(|size| *size == page);
        assert!(full(&rows.iter().map(Vec::len).collect::<Vec<_>>()));
        let mut named: Vec<_> = whole.iter().map(|row| row.entity).collect();
        named.dedup();
        assert_eq!(entities.concat(), named, "each entity once");
        assert!(full(&entities.iter().map(Vec::len).collect::<Vec<_>>()));
        assert_eq!(
            paged(40, page, usize::MAX),
            (rows, entities, whole),
            "hidden rows neither fill nor split a page of {page}"
        );
    }
    let (rows, entities, whole) = paged(0, 2, 2);
    assert_eq!(rows.concat(), whole[..4], "a visitor may stop early");
    assert_eq!(entities.len(), 2);
}
