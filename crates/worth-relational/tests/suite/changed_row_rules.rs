//! Net row and relation edits, tracked candidate reads and rule rollout.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use worth_authz::FieldPolicy;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, ChangeInputs, CommitOutcome, ConflictReason, Error, Home, InvariantChanges,
    InvariantDecl, InvariantRefusal, RelationDecl, Schema, SchemaBuilder, WalkDirection, MAIN,
    MAX_FOLLOW_NODES,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{GraphLaw, Value};

use super::fixture::{clock, config, SCOPE};

const FOLDER: TableId = TableId::new(11);
const ITEM: TableId = TableId::new(12);
const LIMIT: SchemaAspectId = SchemaAspectId::new(1);
const SIZE: SchemaAspectId = SchemaAspectId::new(2);
const CONTAINS: u32 = 3;
const ROOT: EntityId = EntityId::new(FOLDER, 1, 0);
const FIRST: EntityId = EntityId::new(ITEM, 1, 0);

fn files() -> SchemaBuilder {
    Schema::builder()
        .table(FOLDER)
        .table(ITEM)
        .aspect(AspectDecl::field(LIMIT, FOLDER, FieldPolicy::Open))
        .aspect(AspectDecl::field(SIZE, ITEM, FieldPolicy::Open))
        .relation(RelationDecl::new(CONTAINS, FOLDER, ITEM).laws(&[GraphLaw::Owned]))
}

fn inputs() -> ChangeInputs {
    ChangeInputs {
        watched: BTreeMap::from([(ITEM, vec![SIZE])]),
        reads: BTreeMap::from([(FOLDER, vec![LIMIT]), (ITEM, vec![SIZE])]),
        links: BTreeMap::from([(CONTAINS, (FOLDER, ITEM))]),
    }
}

fn checked(
    check: impl Fn(&InvariantChanges<'_>) -> Result<(), InvariantRefusal> + Send + Sync + 'static,
) -> Home {
    let rule = InvariantDecl::changes("files", inputs(), check).unwrap();
    let schema = files().invariant(rule).build().unwrap();
    Home::open(RamMedia::new(&RamDisk::new()), schema, config(&clock()))
        .unwrap()
        .0
}

#[derive(Debug, Eq, PartialEq)]
struct Visit {
    rows: usize,
    links: usize,
    reads: Vec<(EntityId, bool)>,
}

fn delete_one(count: u64) -> Visit {
    let log = Arc::new(Mutex::new(Vec::new()));
    let seen = log.clone();
    let home = checked(move |changes| {
        let mut ids = BTreeSet::new();
        for (before, after) in changes.rows() {
            ids.insert(after.as_ref().or(before.as_ref()).unwrap().entity);
        }
        for &(kind, from, to, added) in changes.links() {
            assert_eq!((kind, from), (CONTAINS, ROOT));
            assert_eq!(added, changes.rows().len() > 1);
            ids.extend([from, to]);
        }
        let reads = ids
            .into_iter()
            .map(|id| {
                let row = changes.candidate(id).unwrap();
                (id, row.is_some())
            })
            .collect();
        seen.lock().unwrap().push(Visit {
            rows: changes.rows().len(),
            links: changes.links().len(),
            reads,
        });
        Ok(())
    });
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
    let initial = log.lock().unwrap().pop().unwrap();
    assert_eq!(
        (initial.rows, initial.links, initial.reads.len()),
        (count as usize, count as usize, count as usize + 1)
    );
    home.act(MAIN, |tx| tx.put(ROOT, LIMIT, vec![Value::Int(20)]))
        .unwrap();
    assert!(
        log.lock().unwrap().is_empty(),
        "a permitted read is not a watch"
    );
    home.act(MAIN, |tx| tx.delete(FIRST)).unwrap();
    let mut calls = log.lock().unwrap();
    assert_eq!(calls.len(), 1);
    calls.pop().unwrap()
}

#[test]
fn deleting_one_owned_item_visits_the_same_two_keys_at_both_sizes() {
    assert_eq!(MAX_FOLLOW_NODES, 256);
    let small = delete_one(500);
    assert_eq!(
        small,
        Visit {
            rows: 1,
            links: 1,
            reads: vec![(ROOT, true), (FIRST, false)],
        }
    );
    assert_eq!(delete_one(5000), small);
}

#[test]
fn both_a_missing_candidate_and_its_fields_fence_a_stale_writer() {
    for missing in [true, false] {
        let home = checked(|changes| {
            if let Some(folder) = changes.candidate(ROOT).unwrap()
                && folder.aspects[0].as_deref() == Some(&[Value::Int(0)])
            {
                return Err(InvariantRefusal("folder closed".into()));
            }
            Ok(())
        });
        if !missing {
            home.act(MAIN, |tx| {
                tx.insert(ROOT, 0, SCOPE)?;
                tx.put(ROOT, LIMIT, vec![Value::Int(1)])
            })
            .unwrap();
        }
        let mut stale = home.begin(MAIN, None).unwrap();
        stale.stage(|tx| tx.insert(FIRST, 0, SCOPE)).unwrap();
        home.act(MAIN, |tx| {
            if missing {
                tx.insert(ROOT, 0, SCOPE)?;
            }
            tx.put(ROOT, LIMIT, vec![Value::Int(0)])
        })
        .unwrap();
        assert!(matches!(
            home.commit(stale),
            CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
        ));
        assert!(matches!(
            home.act(MAIN, |tx| tx.insert(FIRST, 0, SCOPE)),
            Err(Error::RuleViolated { rule: "files", .. })
        ));
    }
}

#[test]
fn reconciliation_rechecks_standing_items_and_links_and_preserves_the_head_on_refusal() {
    for (size, attached, valid) in [(2, true, true), (20, true, false), (2, false, false)] {
        let disk = RamDisk::new();
        let open = |schema| {
            Home::open(RamMedia::new(&disk), schema, config(&clock()))
                .unwrap()
                .0
        };
        let home = open(files().build().unwrap());
        home.act(MAIN, |tx| {
            tx.insert(ROOT, 0, SCOPE)?;
            tx.insert(FIRST, 0, SCOPE)?;
            tx.put(FIRST, SIZE, vec![Value::Int(size)])?;
            if attached {
                tx.relate(CONTAINS, ROOT, FIRST)?;
            }
            Ok(())
        })
        .unwrap();
        let head = home.branch(MAIN).unwrap().head();
        home.close().unwrap();
        drop(home);
        let rule = InvariantDecl::changes("files", inputs(), move |changes| {
            let [(None, Some(row))] = changes.rows() else {
                panic!("expected one standing item")
            };
            assert_eq!(row.entity, FIRST);
            assert_eq!(
                row.aspects[0].as_deref(),
                Some([Value::Int(size)].as_slice())
            );
            let parents = changes
                .neighbors(CONTAINS, WalkDirection::In, FIRST)
                .unwrap();
            if attached {
                assert_eq!(changes.links(), &[(CONTAINS, ROOT, FIRST, true)]);
                assert_eq!(parents, [ROOT]);
            } else {
                assert!(changes.links().is_empty() && parents.is_empty());
            }
            if changes.links().is_empty() || row.aspects[0].as_deref() != Some(&[Value::Int(2)]) {
                return Err(InvariantRefusal(
                    "item requires a folder and a small size".into(),
                ));
            }
            Ok(())
        })
        .unwrap();
        let home = open(files().invariant(rule).build().unwrap());
        assert_eq!(home.reconciliation_status().unwrap().pending, [MAIN]);
        let result = home.reconcile_branch(MAIN);
        if valid {
            result.unwrap();
            assert!(home.reconciliation_status().unwrap().all_reconciled);
        } else {
            assert!(matches!(
                result,
                Err(Error::RuleViolated { rule: "files", .. })
            ));
            assert_eq!(home.branch(MAIN).unwrap().head(), head);
            assert_eq!(home.reconciliation_status().unwrap().pending, [MAIN]);
        }
    }
}

#[test]
fn assembly_validates_inputs_and_the_digest_binds_each_access_mode() {
    let assemble = |inputs| {
        let rule = InvariantDecl::changes("files", inputs, |_| Ok(()))?;
        files().invariant(rule).build()
    };
    let base = assemble(inputs()).unwrap().invariant_digest();
    let mut plan = inputs();
    plan.reads.remove(&ITEM);
    assert_ne!(assemble(plan.clone()).unwrap().invariant_digest(), base);
    plan.reads.insert(ITEM, vec![LIMIT]);
    assert!(matches!(assemble(plan), Err(Error::Schema(_))));
    let mut plan = inputs();
    plan.links.clear();
    assert_ne!(assemble(plan.clone()).unwrap().invariant_digest(), base);
    plan.links.insert(CONTAINS, (ITEM, FOLDER));
    assert!(matches!(assemble(plan), Err(Error::Schema(_))));
    let mut plan = inputs();
    plan.watched.clear();
    assert_ne!(assemble(plan.clone()).unwrap().invariant_digest(), base);
    plan.watched.insert(TableId::new(33), vec![]);
    assert!(matches!(assemble(plan), Err(Error::UnknownTable(_))));
}

#[test]
fn an_empty_adjacency_fences_just_the_folder_read_by_the_rule() {
    let other = EntityId::new(FOLDER, 2, 0);
    let sibling = EntityId::new(ITEM, 2, 0);
    for folder in [ROOT, other] {
        let home = checked(|changes| {
            if changes
                .rows()
                .iter()
                .any(|(_, after)| after.as_ref().is_some_and(|r| r.entity == FIRST))
                && !changes
                    .neighbors(CONTAINS, WalkDirection::Out, ROOT)
                    .unwrap()
                    .is_empty()
            {
                return Err(InvariantRefusal("requires an empty folder".into()));
            }
            Ok(())
        });
        home.act(MAIN, |tx| {
            for id in [ROOT, other, sibling] {
                tx.insert(id, 0, SCOPE)?;
            }
            Ok(())
        })
        .unwrap();
        let mut stale = home.begin(MAIN, None).unwrap();
        stale.stage(|tx| tx.insert(FIRST, 0, SCOPE)).unwrap();
        home.act(MAIN, |tx| tx.relate(CONTAINS, folder, sibling))
            .unwrap();
        let outcome = home.commit(stale);
        if folder == ROOT {
            assert!(matches!(
                outcome,
                CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
            ));
            assert!(matches!(
                home.act(MAIN, |tx| tx.insert(FIRST, 0, SCOPE)),
                Err(Error::RuleViolated { rule: "files", .. })
            ));
        } else {
            assert!(matches!(outcome, CommitOutcome::Committed(_)));
        }
    }
}

#[test]
fn a_link_only_rule_reconciles_existing_edges_and_ignores_row_edits() {
    let disk = RamDisk::new();
    let open = |schema| {
        Home::open(RamMedia::new(&disk), schema, config(&clock()))
            .unwrap()
            .0
    };
    let home = open(files().build().unwrap());
    home.act(MAIN, |tx| {
        tx.insert(ROOT, 0, SCOPE)?;
        tx.insert(FIRST, 0, SCOPE)?;
        tx.relate(CONTAINS, ROOT, FIRST)
    })
    .unwrap();
    home.close().unwrap();
    drop(home);

    let mut plan = inputs();
    plan.watched.clear();
    let rule = InvariantDecl::changes("empty", plan, |changes| {
        assert!(changes.rows().is_empty());
        let &[(_, ROOT, FIRST, added)] = changes.links() else {
            panic!("expected one link")
        };
        if added {
            return Err(InvariantRefusal("folder must be empty".into()));
        }
        Ok(())
    })
    .unwrap();
    let home = open(files().invariant(rule).build().unwrap());
    home.act(MAIN, |tx| tx.put(FIRST, SIZE, vec![Value::Int(1)]))
        .unwrap();
    assert!(matches!(
        home.reconcile_branch(MAIN),
        Err(Error::RuleViolated { rule: "empty", .. })
    ));
    home.act(MAIN, |tx| tx.unrelate(CONTAINS, ROOT, FIRST))
        .unwrap();
    home.reconcile_branch(MAIN).unwrap();
    assert!(home.reconciliation_status().unwrap().all_reconciled);
}
