//! Each plan creates its own subject. Only the heavy stage reads the
//! spatial index, and only the final boundary stage writes it.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

const TASK: TableId = TableId::new(71);
const VIA_TASK: u32 = 71;
const GROUP: SchemaAspectId = SchemaAspectId::new(71);
const INPUT: SchemaAspectId = SchemaAspectId::new(72);
const KERNEL: SchemaAspectId = SchemaAspectId::new(73);
const SUPPORT: SchemaAspectId = SchemaAspectId::new(74);
const BOUNDARY: SchemaAspectId = SchemaAspectId::new(75);

#[derive(Default)]
struct Kernels {
    calls: [AtomicUsize; 9],
    peak: AtomicUsize,
    active: AtomicUsize,
    gate: Mutex<usize>,
    arrived: Condvar,
}

impl Kernels {
    fn start(&self, parallel: bool) {
        for calls in &self.calls {
            calls.store(0, SeqCst);
        }
        self.peak.store(0, SeqCst);
        *self.gate.lock().unwrap() = if parallel { 4 } else { 0 };
    }

    fn enter(&self, rank: usize) {
        self.calls[rank].fetch_add(1, SeqCst);
        if !(2..=5).contains(&rank) {
            return;
        }
        let active = self.active.fetch_add(1, SeqCst) + 1;
        self.peak.fetch_max(active, SeqCst);
        let mut wait = self.gate.lock().unwrap();
        if active == *wait {
            *wait = 0;
            self.arrived.notify_all();
        } else if *wait != 0 {
            let (mut wait, _) = self
                .arrived
                .wait_timeout_while(wait, Duration::from_secs(5), |w| *w != 0)
                .unwrap();
            *wait = 0;
            self.arrived.notify_all();
        }
        self.active.fetch_sub(1, SeqCst);
    }

    fn check(&self, twins: &Twins) {
        let [serial, parallel] = twins.reports;
        assert_eq!(self.peak.load(SeqCst), 4, "{parallel:?}");
        assert_eq!([2, 3, 4, 5].map(|i| self.calls[i].load(SeqCst)), [1; 4]);
        assert!(parallel.max_in_flight >= 4);
        assert_eq!(parallel.dag_waves, serial.dag_waves);
    }
}

fn pipeline(counts: Arc<Kernels>, needs_base_plan: bool) -> Schema {
    let plan = DerivedDecl::tracked(WINNER, move |reads, id| {
        if needs_base_plan && let Some(base) = reads.earlier()?.first() {
            // On a rebuild from nothing the stock plan is initially dirty.
            // Its consumers may start only after it becomes current.
            reads
                .get(*base, WINNER)?
                .ok_or_else(|| Unproduced::refused("missing base plan"))?;
        }
        let owner = reads.get(id, OWNER)?.unwrap();
        let score = reads.get(id, SCORE)?.unwrap();
        reads.emit(
            TASK,
            InlineBytes::default(),
            vec![(GROUP, owner.to_vec()), (INPUT, score.to_vec())],
        )?;
        Ok(DerivedOutput::Inline(score.to_vec()))
    });
    let heavy = DerivedDecl::tracked(KERNEL, move |reads, id| {
        let rank = reads.rank()?.unwrap() as usize;
        let owner = reads.follow(id, GROUP, 0)?.unwrap();
        let [Value::Int(x)] = *reads.get(id, INPUT)?.unwrap() else {
            panic!()
        };
        let mut result = x;
        if rank != 1 {
            let hits = reads.probe_earlier(owner, GRID, unit_cube(x).0)?;
            if hits.is_empty() {
                return Err(Unproduced::refused("missing stock"));
            }
            for hit in hits {
                let [Value::Int(v), _] = *reads.get(hit, SPAN)?.unwrap() else {
                    panic!()
                };
                result += v;
            }
        }
        counts.enter(rank);
        Ok(DerivedOutput::Inline(vec![Value::Int(result)]))
    });
    let support = DerivedDecl::tracked(SUPPORT, |reads, id| {
        let value = reads.get(id, KERNEL)?.unwrap();
        Ok(DerivedOutput::Inline(value.to_vec()))
    });
    let boundary = DerivedDecl::tracked(BOUNDARY, |reads, id| {
        let owner = reads.get(id, GROUP)?.unwrap();
        let [Value::Int(x)] = *reads.get(id, INPUT)?.unwrap() else {
            panic!()
        };
        let [Value::Int(v)] = *reads.get(id, SUPPORT)?.unwrap() else {
            panic!()
        };
        let positions = if reads.rank()? == Some(1) {
            (2..=8).map(|r| r * 10).collect()
        } else {
            vec![x]
        };
        for position in positions {
            reads.emit(
                ITEM,
                InlineBytes::try_new(position.to_le_bytes()).unwrap(),
                vec![
                    (PARENT, owner.to_vec()),
                    (POSITION, vec![Value::Int(position)]),
                    (SPAN, vec![Value::Int(v), Value::Int(v + 1)]),
                ],
            )?;
        }
        Ok(DerivedOutput::Inline(vec![Value::Int(v)]))
    });
    let mut builder = indexed_items(
        ranked_with(SCORE, |cell| {
            let [Value::Int(score)] = cell else { panic!() };
            if *score < 10 {
                worth_value::Footprint::All
            } else {
                worth_value::Footprint::Keys(vec![*score as u64])
            }
        })
        .table(TASK)
        .table(ITEM),
    )
    .relation(RelationDecl::new(VIA_TASK, TASK, TEAM).laws(&[
        GraphLaw::Cardinality {
            max_out: Some(1),
            max_in: None,
        },
        GraphLaw::SamePartition,
    ]))
    .policy(
        [VIA, VIA_ITEM, VIA_TASK]
            .into_iter()
            .fold(RebacPolicy::new(), |p, r| {
                p.inherit_through(RelationKind::new(r))
            }),
    )
    .disclosed_with(TASK, TEAM, VIA_TASK);
    for aspect in [GROUP, INPUT, KERNEL, SUPPORT, BOUNDARY] {
        builder = builder.aspect(AspectDecl::field(aspect, TASK, FieldPolicy::Open));
    }
    builder
        .derived(
            plan.observes(Observed::Aspect(WINNER), Reach::EarlierRanks)
                .emits(TASK)
                .disclosed_emission(TASK, GROUP)
                .ranked(RANK, OWNER),
        )
        .derived(
            heavy
                .ranked(RANK, OWNER)
                .observes(Observed::Index(GRID), Reach::EarlierRanks),
        )
        .derived(support.ranked(RANK, OWNER).observes(
            worth_relational::Observed::Aspect(KERNEL),
            worth_relational::Reach::Settled,
        ))
        .derived(
            boundary
                .emits(ITEM)
                .disclosed_emission(ITEM, PARENT)
                .ranked(RANK, OWNER)
                .observes(
                    worth_relational::Observed::Aspect(SUPPORT),
                    worth_relational::Reach::Settled,
                ),
        )
        .build()
        .unwrap()
}

fn stock() -> (Twins, Arc<Kernels>, EntityId, EntityId) {
    let kernels = Arc::new(Kernels::default());
    let mut twins = Twins::new(pipeline(kernels.clone(), false));
    let (team, base) = twins.commit(|tx| {
        let team = tx
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        (team, insert(tx, team, 1, 1))
    });
    (twins, kernels, team, base)
}

fn add(twins: &mut Twins, kernels: &Kernels, team: EntityId, last: u64) -> Vec<EntityId> {
    twins.observed(
        |tx| {
            (2..=last)
                .map(|r| insert(tx, team, r, if r == 7 { 60 } else { r as i64 * 10 }))
                .collect()
        },
        |at| kernels.start(at == 1),
    )
}

#[test]
fn a_cold_rebuild_releases_all_plans_after_stock_settles() {
    let kernels = Arc::new(Kernels::default());
    let mut twins = Twins::new(pipeline(kernels.clone(), true));
    twins.observed(
        |tx| {
            let team = tx
                .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
                .unwrap();
            for r in (2..=5).rev() {
                insert(tx, team, r, r as i64 * 10);
            }
            insert(tx, team, 1, 1);
        },
        |at| kernels.start(at == 1),
    );
    kernels.check(&twins);
    assert_eq!(kernels.calls[1].load(SeqCst), 1);
    assert_eq!(twins.reports[1].dag_waves, 8);
}

#[test]
fn emitted_subjects_run_disjoint_kernels_together() {
    let (mut twins, kernels, team, _) = stock();
    add(&mut twins, &kernels, team, 5);
    kernels.check(&twins);
    assert_eq!(twins.reports[1].dag_waves, 4);
}

#[test]
fn a_shared_boundary_orders_only_the_intersecting_kernels() {
    let (mut twins, kernels, team, _) = stock();
    add(&mut twins, &kernels, team, 8);
    kernels.check(&twins);
    assert_eq!([6, 7, 8].map(|i| kernels.calls[i].load(SeqCst)), [1, 1, 1]);
    assert_eq!(twins.reports[1].dag_waves, 8);
}

#[test]
fn resizing_stock_retains_disjoint_kernels_through_child_preemption() {
    let (mut twins, kernels, team, base) = stock();
    add(&mut twins, &kernels, team, 5);
    twins.observed(
        |tx| tx.put(base, SCORE, vec![Value::Int(3)]).unwrap(),
        |at| kernels.start(at == 1),
    );
    kernels.check(&twins);
    assert!(twins.reports[1].dag_nodes_executed >= 4);
}

#[test]
fn seeded_resizes_and_moving_intersections_match_every_serial_delta() {
    for seed in 0..4_u64 {
        let (mut twins, kernels, team, base) = stock();
        let rows = add(&mut twins, &kernels, team, 8);
        kernels.start(false);
        for step in 0..12_u64 {
            let bits = worth_id::derive(
                worth_id::Domain::Slot,
                &[&seed.to_le_bytes(), &step.to_le_bytes()],
            );
            twins.commit(|tx| {
                if step % 3 == 0 {
                    tx.put(base, SCORE, vec![Value::Int(i64::from(bits[0]))])
                        .unwrap();
                }
                for pair in bits.as_chunks::<2>().0.iter().take(3) {
                    let id = rows[usize::from(pair[0]) % rows.len()];
                    tx.put(id, SCORE, vec![Value::Int(i64::from(2 + pair[1] % 7) * 10)])
                        .unwrap();
                }
            });
        }
    }
}

#[test]
fn another_settlement_in_the_same_transaction_preserves_prior_child_identities() {
    let plan = DerivedDecl::tracked(WINNER, |reads, id| {
        let owner = reads.get(id, OWNER)?.unwrap();
        let [Value::Int(count)] = *reads.get(id, SCORE)?.unwrap() else {
            panic!()
        };
        for x in 0..count {
            reads.emit(
                ITEM,
                InlineBytes::try_new(x.to_le_bytes()).unwrap(),
                vec![(PARENT, owner.to_vec()), (POSITION, vec![Value::Int(x)])],
            )?;
        }
        Ok(DerivedOutput::Inline(vec![Value::Int(count)]))
    });
    let child = DerivedDecl::tracked(CHILD, |reads, id| {
        Ok(DerivedOutput::Inline(
            reads.get(id, POSITION)?.unwrap().to_vec(),
        ))
    });
    let db = Race::new(
        indexed_items(ranked().table(ITEM))
            .aspect(AspectDecl::field(CHILD, ITEM, FieldPolicy::Open))
            .derived(
                plan.emits(ITEM)
                    .disclosed_emission(ITEM, PARENT)
                    .ranked(RANK, OWNER),
            )
            .derived(child.ranked(RANK, OWNER))
            .build()
            .unwrap(),
    );
    let mut tx = db.begin(&db.genesis, 1);
    let team = tx
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    let first = insert(&mut tx, team, 1, 1);
    insert(&mut tx, team, 2, 1);
    let area = Aabb::quantize([0.0; 3], [3.0; 3]).unwrap();
    worth_relational::settle_unsealed(&mut tx, &unbounded(parallel())).unwrap();
    let original = tx.spatial(GRID, &area).unwrap();
    assert_eq!(original.len(), 2);
    tx.put(first, SCORE, vec![Value::Int(2)]).unwrap();
    worth_relational::settle_unsealed(&mut tx, &unbounded(parallel())).unwrap();
    let expanded = tx.spatial(GRID, &area).unwrap();
    assert_eq!(expanded.len(), 3);
    for id in original {
        assert!(expanded.contains(&id));
        assert_eq!(
            tx.get(id, CHILD).unwrap().unwrap().as_slice(),
            &[Value::Int(0)]
        );
    }
}
