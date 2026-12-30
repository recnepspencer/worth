//! Neither writer reads the other writer's rows. The only conflict is
//! the empty predicate recorded by the newly enabled reader.
use super::co_disclosure_world::{tables, CELL, CELLS, PEEK, POINTS, SHEET, VALUE, WALKED};
use super::fixture::{clock, open, SCOPE};
use worth_authz::RebacPolicy;
use worth_home::CommitOutcome;
use worth_id::EntityId;
use worth_relational::{
    ConflictReason, DerivedDecl, DerivedOutput, Error, IndexDecl, IndexQuery, Tx, MAIN,
};
use worth_store::RamDisk;
use worth_value::Value;

fn insert(tx: &mut Tx, sheet: EntityId, n: i64) -> Result<EntityId, Error> {
    let cell = tx.create_child(CELL, sheet)?;
    tx.put(cell, POINTS, vec![Value::Entity(sheet)])?;
    tx.put(cell, VALUE, vec![Value::Int(n)])?;
    Ok(cell)
}

fn concurrent_insert(neighbor: bool, n: i64) -> CommitOutcome {
    let decl = if neighbor {
        IndexDecl::Ordered {
            aspect: VALUE,
            field: 0,
        }
    } else {
        IndexDecl::Interval {
            aspect: VALUE,
            low: 0,
            high: 0,
        }
    };
    let reader = DerivedDecl::tracked(PEEK, move |reads, cell| {
        let mut count = 0;
        if reads.get(cell, WALKED)?.is_some()
            && let Some(sheet) = reads.follow(cell, POINTS, 0)?
        {
            let query = if neighbor {
                IndexQuery::Neighbor {
                    key: Value::Int(10).ordered_key().unwrap(),
                    end: None,
                    predecessor: true,
                    inclusive: false,
                }
            } else {
                IndexQuery::Stab(Value::Int(7))
            };
            count = reads.probe_owned(sheet, VALUE, query)?.len();
        }
        Ok(DerivedOutput::Inline(vec![Value::UInt(count as u64)]))
    })
    .reads_indexes();
    let schema = CELLS
        .declare(tables())
        .policy(CELLS.inherited(RebacPolicy::new()))
        .index(decl)
        .partition_index(VALUE, POINTS)
        .derived(reader)
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    let ((sheet, cell), _) = home
        .act(MAIN, |tx| {
            let sheet = tx.create_owner(SHEET, SCOPE)?;
            Ok((sheet, insert(tx, sheet, 4)?))
        })
        .unwrap();
    let mut stale = home.begin(MAIN, None).unwrap();
    stale.put(cell, WALKED, vec![Value::Int(1)]).unwrap();
    home.act(MAIN, |tx| insert(tx, sheet, n)).unwrap();
    home.commit(stale)
}

#[test]
fn only_an_insert_inside_the_selected_extent_or_gap_refuses_the_writer() {
    for neighbor in [false, true] {
        assert!(matches!(
            concurrent_insert(neighbor, 7),
            CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
        ));
        let actual = concurrent_insert(neighbor, 3);
        assert!(
            matches!(actual, CommitOutcome::Committed(_)),
            "{neighbor} {actual:?}"
        );
    }
}

#[test]
fn interval_projection_waits_for_its_ranked_endpoint() {
    use super::co_disclosure_world::NAMED;
    use worth_authz::FieldPolicy;
    use worth_id::SchemaAspectId;
    use worth_relational::AspectDecl;

    const WINDOW: SchemaAspectId = SchemaAspectId::new(90);
    let (rank, order) = DerivedDecl::rank_index(CELL, NAMED, FieldPolicy::Open);
    let endpoint = DerivedDecl::tracked(WALKED, |reads, id| {
        let fields = reads.get(id, VALUE)?;
        let Some([Value::Int(start)]) = fields.as_deref() else {
            return Ok(DerivedOutput::Absent);
        };
        Ok(DerivedOutput::Inline(vec![Value::Int(start + 5)]))
    })
    .ranked_auto(NAMED, POINTS, &[], &[]);
    let projection = DerivedDecl::new(WINDOW, &[VALUE, WALKED], |_, inputs| {
        let [Some([start]), Some([end])] = inputs else {
            return Ok(DerivedOutput::Absent);
        };
        Ok(DerivedOutput::Inline(vec![start.clone(), end.clone()]))
    });
    let reader = DerivedDecl::tracked(PEEK, |reads, id| {
        let sheet = reads.follow(id, POINTS, 0)?.unwrap();
        let hits = reads.probe_owned(sheet, WINDOW, IndexQuery::Stab(Value::Int(7)))?;
        Ok(DerivedOutput::Inline(vec![Value::UInt(hits.len() as u64)]))
    })
    .reads_indexes();
    let schema = CELLS
        .declare(tables())
        .policy(CELLS.inherited(RebacPolicy::new()))
        .aspect(rank)
        .derived(order.footprint(NAMED, |cell| {
            let [Value::UInt(rank)] = cell else { panic!() };
            Ok(worth_value::Footprint::Keys(vec![*rank]).into())
        }))
        .derived(endpoint)
        .aspect(
            AspectDecl::fields(WINDOW, CELL, &[FieldPolicy::Open; 2])
                .projected_from(Box::new([VALUE, WALKED]), None),
        )
        .derived(projection)
        .index(IndexDecl::Interval {
            aspect: WINDOW,
            low: 0,
            high: 1,
        })
        .partition_index(WINDOW, POINTS)
        .derived(reader)
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    let (cell, _) = home
        .act(MAIN, |tx| {
            let sheet = tx.create_owner(SHEET, SCOPE)?;
            let cell = insert(tx, sheet, 3)?;
            tx.put(cell, NAMED, vec![Value::UInt(1)])?;
            Ok(cell)
        })
        .unwrap();
    let count = || home.begin(MAIN, None).unwrap().get(cell, PEEK).unwrap();
    assert_eq!(count(), Some(vec![Value::UInt(1)]));
    home.act(MAIN, |tx| tx.put(cell, VALUE, vec![Value::Int(10)]))
        .unwrap();
    assert_eq!(count(), Some(vec![Value::UInt(0)]));
}

#[test]
fn an_older_footprint_layout_rebuilds_clean_postings_on_first_edit() {
    use super::co_disclosure_world::NAMED;
    use super::fixture::checkpoint::corrupt_record;
    use std::sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        Arc,
    };
    use worth_authz::FieldPolicy;
    use worth_id::{Derivation, Domain};
    use worth_store::{RamMedia, Store, StoreConfig};
    use worth_value::Footprint;

    let clean = Arc::new(AtomicBool::new(false));
    let seen = clean.clone();
    let ran = Arc::new(AtomicBool::new(false));
    let executed = ran.clone();
    let (rank, order) = DerivedDecl::rank_index(CELL, NAMED, FieldPolicy::Open);
    let schema = CELLS
        .declare(tables())
        .policy(CELLS.inherited(RebacPolicy::new()))
        .aspect(rank)
        .derived(order.footprint(NAMED, move |fields| {
            let [Value::UInt(n)] = fields else { panic!() };
            if *n == 2 {
                seen.store(true, SeqCst);
            }
            Ok(Footprint::Keys(vec![*n]).into())
        }))
        .derived(
            DerivedDecl::tracked(WALKED, move |reads, id| {
                executed.store(true, SeqCst);
                Ok(DerivedOutput::Inline(
                    reads.get(id, VALUE)?.unwrap().to_vec(),
                ))
            })
            .ranked_auto(NAMED, POINTS, &[], &[]),
        )
        .build()
        .unwrap();
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema.clone(), &clock);
    let (first, _) = home
        .act(MAIN, |tx| {
            let sheet = tx.create_owner(SHEET, SCOPE)?;
            let first = insert(tx, sheet, 1)?;
            let second = insert(tx, sheet, 2)?;
            tx.put(first, NAMED, vec![Value::UInt(1)])?;
            tx.put(second, NAMED, vec![Value::UInt(2)])?;
            Ok(first)
        })
        .unwrap();
    home.checkpoint().unwrap();
    let config = StoreConfig::new(home.home_id());
    drop(home);

    assert!(ran.swap(false, SeqCst));
    clean.store(false, SeqCst);
    let home = open(&disk, schema.clone(), &clock);
    assert_eq!(
        home.begin(MAIN, None).unwrap().get(first, WALKED).unwrap(),
        Some(vec![Value::Int(1)])
    );
    assert!(!ran.load(SeqCst));
    assert!(!clean.load(SeqCst));
    drop(home);

    // Keep the program, layout and projection version identical. Replace only
    // the single-stage cache binding, leaving the store checksums valid.
    let (store, recovery) = Store::open(RamMedia::new(&disk), config).unwrap();
    let manifest = store.pages().read(recovery.roots()[0]).unwrap();
    let program = 16 + 4 + 4 * schema.tables().len() + 4;
    let layout = Derivation::new(Domain::Declarations)
        .fixed(&manifest[program + 32..program + 64])
        .finish();
    let digest = |label: &[u8]| {
        Derivation::new(Domain::Declarations)
            .fixed(label)
            .fixed(&manifest[program..program + 32])
            .fixed(&layout)
            .fixed(&schema.derived()[0].output().get().to_le_bytes())
            .fixed(&[1])
            .fixed(&CELL.get().to_le_bytes())
            .fixed(&NAMED.get().to_le_bytes())
            .u64(1)
            .finish()
    };
    drop(store);
    corrupt_record(&disk, &digest(b"footprints-v5"), &digest(b"footprints-v4"));

    clean.store(false, SeqCst);
    let home = open(&disk, schema, &clock);
    assert!(!ran.load(SeqCst));
    assert!(!clean.load(SeqCst));
    for n in [3, 4] {
        home.act(MAIN, |tx| tx.put(first, VALUE, vec![Value::Int(n)]))
            .unwrap();
        assert_eq!(clean.swap(false, SeqCst), n == 3);
        assert_eq!(
            home.begin(MAIN, None).unwrap().get(first, WALKED).unwrap(),
            Some(vec![Value::Int(n)])
        );
    }
}

#[test]
fn equal_output_switches_the_cold_probe_across_crash_and_history() {
    let reader = DerivedDecl::tracked(PEEK, |reads, cell| {
        let sheet = reads.follow(cell, POINTS, 0)?.unwrap();
        let point = reads.get(cell, WALKED)?.unwrap();
        let hits = reads.probe_owned(sheet, VALUE, IndexQuery::Stab(point[0].clone()))?;
        Ok(DerivedOutput::Inline(vec![Value::UInt(hits.len() as u64)]))
    })
    .reads_authored_indexes();
    let schema = CELLS
        .declare(tables())
        .policy(CELLS.inherited(RebacPolicy::new()))
        .index(IndexDecl::Interval {
            aspect: VALUE,
            low: 0,
            high: 0,
        })
        .partition_index(VALUE, POINTS)
        .derived(reader)
        .build()
        .unwrap();
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema.clone(), &clock);
    let ((reader, writer), _) = home
        .act(MAIN, |tx| {
            let sheet = tx.create_owner(SHEET, SCOPE)?;
            let reader = insert(tx, sheet, 0)?;
            tx.put(reader, WALKED, vec![Value::Int(7)])?;
            // Force paged postings with unrelated readers in the same partition.
            for point in 20..64 {
                let other = insert(tx, sheet, 0)?;
                tx.put(other, WALKED, vec![Value::Int(point)])?;
            }
            let writer = insert(tx, sheet, 0)?;
            tx.put(writer, WALKED, vec![Value::Int(99)])?;
            Ok((reader, writer))
        })
        .unwrap();
    home.checkpoint().unwrap();
    let (_, switched) = home
        .act(MAIN, |tx| tx.put(reader, WALKED, vec![Value::Int(8)]))
        .unwrap();
    assert_eq!(switched.derived().cut_off, 1);
    disk.crash();
    drop(home);
    let home = open(&disk, schema, &clock);
    let write = |point, loaded, hits| {
        let (_, receipt) = home
            .act(MAIN, |tx| tx.put(writer, VALUE, vec![Value::Int(point)]))
            .unwrap();
        assert_eq!(receipt.derived().loaded_targets, loaded);
        assert_eq!(
            home.begin(MAIN, None).unwrap().get(reader, PEEK).unwrap(),
            Some(vec![Value::UInt(hits)])
        );
    };
    write(7, 0, 0);
    write(8, 1, 1);
    for _ in 0..3 {
        assert_eq!(
            home.undo(&home.expected_head(MAIN).unwrap(), None)
                .unwrap()
                .derived()
                .evaluated,
            0
        );
    }
    write(8, 0, 0);
    write(7, 1, 1);
}

#[test]
fn historical_causal_inspection_settles_deep_chains_under_staged_indexes() {
    let chain = DerivedDecl::tracked(PEEK, |reads, cell| {
        let mut depth = 1u64;
        if let Some(prev) = reads.follow(cell, WALKED, 0)?
            && let Some(fields) = reads.get(prev, PEEK)?
            && let Value::UInt(parent_depth) = fields[0]
        {
            depth += parent_depth;
        }
        Ok(DerivedOutput::Inline(vec![Value::UInt(depth)]))
    })
    .reads_indexes();
    let schema = CELLS
        .declare(tables())
        .policy(CELLS.inherited(RebacPolicy::new()))
        .index(IndexDecl::Interval {
            aspect: VALUE,
            low: 0,
            high: 0,
        })
        .partition_index(VALUE, POINTS)
        .derived(chain)
        .build()
        .unwrap();
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema, &clock);
    let who = super::fixture::principal(1);
    super::fixture::admit(&home, who, SCOPE, &[worth_authz::Ability::Read]);
    let (cells, first) = home
        .act(MAIN, |tx| {
            let sheet = tx.create_owner(SHEET, SCOPE)?;
            let mut cells = Vec::new();
            for i in 0..6 {
                cells.push(insert(tx, sheet, i)?);
            }
            // Point earlier entity IDs at later ones so wave settlement
            // visits blocked dependents before their dependencies.
            for pair in cells.windows(2) {
                tx.put(pair[0], WALKED, vec![Value::Entity(pair[1])])?;
            }
            Ok(cells)
        })
        .unwrap();
    // Advance the branch so `first` is historical (`snapshot.derived == None`).
    home.act(MAIN, |tx| tx.put(cells[5], VALUE, vec![Value::Int(99)]))
        .unwrap();
    let view = home.view(MAIN, who, first.commit()).unwrap();
    let budget = worth_relational::CausalBudget {
        max_depth: 8,
        max_nodes: 16,
    };
    let tree = view.why_derived(cells[0], PEEK, budget).unwrap().unwrap();
    for pair in cells.windows(2) {
        assert!(tree.edges.contains(&((pair[0], PEEK), (pair[1], PEEK))));
    }
    let impact = view.impact(cells[5], PEEK, budget).unwrap();
    assert_eq!(impact.derived.len(), 5);
}
