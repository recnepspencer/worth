//! The writer fence reveals hidden scans even if a check only receives
//! the expected rows. A sibling edit changes a field, and a sibling deletion
//! also changes the directory and the folder's outgoing edge range.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use worth_home::{CommitOutcome, Home};
use worth_id::EntityId;
use worth_relational::{
    ConflictReason, EdgeDirection, Error, InvariantChanges, InvariantRefusal, MAIN,
    MAX_FOLLOW_NODES,
};
use worth_value::Value;

use super::{checked, CONTAINS, FIRST, ITEM, LIMIT, ROOT, SCOPE, SIZE};

#[derive(Debug, Eq, PartialEq)]
struct Visit {
    rows: Vec<EntityId>,
    links: Vec<(u32, EntityId, EntityId, bool)>,
    parents: Vec<(EntityId, Vec<EntityId>)>,
    reads: Vec<(EntityId, bool)>,
}

fn inspect(changes: &InvariantChanges<'_>) -> (Visit, bool) {
    let mut visit = Visit {
        rows: Vec::new(),
        links: changes.links().to_vec(),
        parents: Vec::new(),
        reads: Vec::new(),
    };
    let mut ids = BTreeSet::new();
    let mut largest = 0;
    for (before, after) in changes.rows() {
        let item = after.as_ref().or(before.as_ref()).unwrap().entity;
        visit.rows.push(item);
        ids.insert(item);
        let parents = changes
            .neighbors(CONTAINS, EdgeDirection::In, item)
            .unwrap();
        ids.extend(&parents);
        visit.parents.push((item, parents));
        if let Some(row) = after {
            let Some([Value::Int(size)]) = row.aspects[0].as_deref() else {
                panic!("item size missing")
            };
            largest = largest.max(*size);
        }
    }
    for &(_, from, to, _) in &visit.links {
        ids.extend([from, to]);
    }
    let mut fits = true;
    for id in ids {
        let row = changes.candidate(id).unwrap();
        visit.reads.push((id, row.is_some()));
        if id == ROOT {
            let row = row.unwrap();
            let Some([Value::Int(limit)]) = row.aspects[0].as_deref() else {
                panic!("folder limit missing")
            };
            fits = largest <= *limit;
        }
    }
    (visit, fits)
}

fn take_visit(log: &Mutex<Vec<Visit>>) -> Visit {
    let mut calls = log.lock().unwrap();
    assert_eq!(calls.len(), 1);
    calls.pop().unwrap()
}

fn populate(home: &Home, count: u64, log: &Mutex<Vec<Visit>>) {
    home.act(MAIN, |tx| {
        tx.insert(ROOT, 0, SCOPE)?;
        tx.put(ROOT, LIMIT, vec![Value::Int(10)])?;
        for slot in 1..=count {
            let item = EntityId::new(ITEM, slot, 0);
            tx.insert(item, 0, SCOPE)?;
            tx.put(item, SIZE, vec![Value::Int(1)])?;
            tx.relate(CONTAINS, ROOT, item)?;
        }
        Ok(())
    })
    .unwrap();
    let initial = take_visit(log);
    let n = count as usize;
    assert_eq!(
        (
            initial.rows.len(),
            initial.links.len(),
            initial.parents.len(),
            initial.reads.len()
        ),
        (n, n, n, n + 1)
    );
    assert!(initial
        .links
        .iter()
        .all(|&(kind, from, _, added)| (kind, from, added) == (CONTAINS, ROOT, true)));
}

fn exercise(count: u64) -> Vec<Visit> {
    let log = Arc::new(Mutex::new(Vec::new()));
    let seen = log.clone();
    let home = checked(move |changes| {
        let (visit, fits) = inspect(changes);
        seen.lock().unwrap().push(visit);
        if !fits {
            return Err(InvariantRefusal("item exceeds folder limit".into()));
        }
        Ok(())
    });
    populate(&home, count, &log);
    let mut visits = Vec::new();
    let sibling = EntityId::new(ITEM, count, 0);
    for size in [2, 3] {
        let mut local = home.begin(MAIN, None).unwrap();
        local.put(FIRST, SIZE, vec![Value::Int(size)]).unwrap();
        if size == 2 {
            home.act(MAIN, |tx| tx.put(sibling, SIZE, vec![Value::Int(2)]))
                .unwrap();
        } else {
            home.act(MAIN, |tx| tx.delete(sibling)).unwrap();
        }
        log.lock().unwrap().clear();
        // Commit this exact transaction once. Retrying on the new head
        // would mask a false conflict from reading the sibling.
        let outcome = home.commit(local);
        assert!(
            matches!(outcome, CommitOutcome::Committed(_)),
            "sibling edit at {count}: {outcome:?}"
        );
        visits.push(take_visit(&log));
    }

    let mut stale = home.begin(MAIN, None).unwrap();
    stale.put(FIRST, SIZE, vec![Value::Int(5)]).unwrap();
    home.act(MAIN, |tx| tx.put(ROOT, LIMIT, vec![Value::Int(4)]))
        .unwrap();
    assert!(
        log.lock().unwrap().is_empty(),
        "read-only inputs do not trigger the check"
    );
    assert!(matches!(
        home.commit(stale),
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
    ));
    visits.push(take_visit(&log));
    assert!(matches!(
        home.act(MAIN, |tx| tx.put(FIRST, SIZE, vec![Value::Int(5)])),
        Err(Error::RuleViolated { rule: "files", .. })
    ));
    visits.push(take_visit(&log));
    home.act(MAIN, |tx| tx.delete(FIRST)).unwrap();
    visits.push(take_visit(&log));
    visits
}

#[test]
fn local_edits_fence_the_keyed_parent_and_leave_siblings_independent_at_both_sizes() {
    assert_eq!(MAX_FOLLOW_NODES, 256);
    let small = exercise(500);
    // Two disjoint rebases, one stale decision and its fresh refusal.
    assert_eq!(small.len(), 5);
    for visit in &small[..4] {
        assert_eq!(
            *visit,
            Visit {
                rows: vec![FIRST],
                links: vec![],
                parents: vec![(FIRST, vec![ROOT])],
                reads: vec![(ROOT, true), (FIRST, true)],
            }
        );
    }
    assert_eq!(
        small[4],
        Visit {
            rows: vec![FIRST],
            links: vec![(CONTAINS, ROOT, FIRST, false)],
            parents: vec![(FIRST, vec![])],
            reads: vec![(ROOT, true), (FIRST, false)],
        }
    );
    assert_eq!(exercise(5000), small);
}
