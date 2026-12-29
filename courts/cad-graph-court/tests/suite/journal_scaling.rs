//! One durable placement after a checkpoint. Each owner elects an indexed
//! child, each part depends on both present and absent fields.
//!
//! At 10× the 160 blocks and 42,519 parts give 42,679 replacements.
//! The sparse rows and extra reads reproduce 843,583 writes + slots and
//! 1,112,479 recorded reads. Six first-hit watches per owner put the old
//! cumulative list demand at 1,365,056. No application schema is needed.
use cad_graph_court::{
    allocations_during, clock, config, peak_bytes_during, Allocated, HOME, SCOPE,
};
use worth_authz::{FieldPolicy, RebacPolicy, RelationKind};
use worth_home::Home;
use worth_id::{SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, IndexDecl, IndexQuery, LoggedDelta, RelationDecl,
    Schema, MAIN,
};
use worth_store::{RamDisk, RamMedia, Store, StoreConfig};
use worth_value::{decode_admitted, encode_column, DecodeBudget, GraphLaw, Value};

const BLOCK: TableId = TableId::new(20);
const CHILD: TableId = TableId::new(21);
const PART: TableId = TableId::new(22);
const OWNER: SchemaAspectId = SchemaAspectId::new(21);
const KEY: SchemaAspectId = SchemaAspectId::new(22);
const SELECTED: SchemaAspectId = SchemaAspectId::new(23);
const OUTPUT: SchemaAspectId = SchemaAspectId::new(24);
const COUNT: SchemaAspectId = SchemaAspectId::new(25);
const FLAG: SchemaAspectId = SchemaAspectId::new(99);
const SPARSE: u32 = 5_239;
const EXTRA_READS: u64 = 6_665;
const VIA: u32 = 20;

fn key(i: u32) -> Value {
    Value::text(format!("{i:086}"))
}

fn schema() -> Schema {
    let open = FieldPolicy::Open;
    let elect = DerivedDecl::tracked(SELECTED, |reads, block| {
        let count = reads.get(block, COUNT)?;
        let width = match count.as_deref() {
            Some([Value::UInt(n)]) => n.saturating_sub(210) as usize,
            _ => 0,
        };
        let mut selected = Vec::new();
        for i in 0..6 {
            let query = IndexQuery::Neighbor {
                key: if i == 5 {
                    Value::text("!".repeat(86 + width)).ordered_key().unwrap()
                } else {
                    key(i).ordered_key().unwrap()
                },
                end: None,
                inclusive: true,
                predecessor: false,
            };
            let hit = reads.probe_owned_first(block, KEY, query)?;
            selected.push(Value::UInt(hit.map_or(0, |id| id.slot())));
        }
        Ok(DerivedOutput::Inline(selected))
    });
    let output = DerivedDecl::tracked(OUTPUT, |reads, part| {
        let mut sum = 0;
        let mut ordinal = 0;
        for i in 100..125 {
            if let Some(values) = reads.get(part, SchemaAspectId::new(i))?
                && let [Value::UInt(value)] = values.as_ref()
            {
                sum += value;
                if i == 100 {
                    ordinal = *value;
                }
            }
        }
        if ordinal < EXTRA_READS && reads.get(part, FLAG)?.is_some() {
            sum += 1;
        }
        Ok(DerivedOutput::Inline(vec![Value::UInt(sum); 5]))
    });
    let mut builder = Schema::builder()
        .table(BLOCK)
        .table(CHILD)
        .table(PART)
        .aspect(AspectDecl::fields(FLAG, PART, &[]))
        .aspect(AspectDecl::field(COUNT, BLOCK, open))
        .aspect(AspectDecl::field(OWNER, CHILD, open))
        .aspect(AspectDecl::field(KEY, CHILD, open))
        .aspect(AspectDecl::fields(SELECTED, BLOCK, &[open; 6]))
        .aspect(AspectDecl::fields(OUTPUT, PART, &[open; 5]))
        .relation(RelationDecl::new(VIA, CHILD, BLOCK).laws(&[
            GraphLaw::Cardinality {
                max_out: Some(1),
                max_in: None,
            },
            GraphLaw::SamePartition,
        ]))
        .policy(RebacPolicy::new().inherit_through(RelationKind::new(VIA)))
        .disclosed_with(CHILD, BLOCK, VIA)
        .index(IndexDecl::Ordered {
            aspect: KEY,
            field: 0,
        })
        .partition_index(KEY, OWNER)
        .derived(elect.reads_authored_indexes())
        .derived(output);
    for i in 100..125 {
        builder = builder.aspect(AspectDecl::field(SchemaAspectId::new(i), PART, open));
    }
    builder.build().unwrap()
}

struct Cost {
    commit: Allocated,
    peak: i128,
    reopen: Allocated,
    wal: usize,
}

fn run(scale: u32, checkpoints: u32) -> Cost {
    assert_eq!(key(0).ordered_key().unwrap().len(), 89);
    let disk = RamDisk::new();
    let open = || {
        Home::open(RamMedia::new(&disk), schema(), config(&clock()))
            .unwrap()
            .0
    };
    let seed = open();
    seed.act(MAIN, |tx| tx.create_owner(BLOCK, SCOPE)).unwrap();
    for _ in 0..checkpoints {
        seed.checkpoint().unwrap();
    }
    drop(seed);
    let home = open();
    let blocks = scale * 16;
    let parts = scale * 42_519 / 10;
    let ((result, commit), peak) = peak_bytes_during(|| {
        allocations_during(|| {
            home.act(MAIN, |tx| {
                let mut owners = Vec::new();
                for i in 0..blocks {
                    let block = tx.create_owner(BLOCK, SCOPE)?;
                    tx.put(
                        block,
                        COUNT,
                        vec![Value::UInt(u64::from(
                            parts / blocks + u32::from(i < parts % blocks),
                        ))],
                    )?;
                    let child = tx.create_child(CHILD, block)?;
                    tx.put(child, OWNER, vec![Value::Entity(block)])?;
                    tx.put(child, KEY, vec![key(i + 6)])?;
                    owners.push((block, child));
                }
                let mut ids = Vec::new();
                for i in 0..parts {
                    let part = tx.create(PART, u64::from(i % blocks) + 1, SCOPE)?;
                    if i == 0 {
                        tx.put(part, FLAG, vec![])?;
                    }
                    let n = if i < SPARSE * scale / 10 { 4 } else { 5 };
                    for field in 100..100 + n {
                        tx.put(
                            part,
                            SchemaAspectId::new(field),
                            vec![Value::UInt(u64::from(i))],
                        )?;
                    }
                    ids.push(part);
                }
                Ok((owners, ids))
            })
        })
    });
    eprintln!("scale={scale} checkpoints={checkpoints} commit={commit:?} peak={peak}");
    let ((owners, ids), receipt) = result.unwrap();
    assert_eq!(receipt.derived().evaluated, u64::from(blocks + parts));
    let head = receipt.commit().unwrap();
    disk.crash();
    drop(home);
    let bytes = {
        let (_store, recovery) = Store::open(RamMedia::new(&disk), StoreConfig::new(HOME)).unwrap();
        let wal = recovery.records().last().unwrap().payload();
        eprintln!("scale={scale} wal_bytes={}", wal.len());
        // Apply the item budget to the logical column and reproduce the
        // original physical record, including its clock and block packing.
        let recovered = LoggedDelta::from_record(wal).unwrap();
        let column = encode_column(&recovered).unwrap();
        let budget = DecodeBudget::new(
            column.as_bytes().len(),
            DecodeBudget::STORED.depth(),
            900_000,
        );
        let log: LoggedDelta = decode_admitted(column.as_bytes(), budget).unwrap();
        let prepared = LoggedDelta::prepare(log.delta).unwrap().pack().unwrap();
        assert_eq!(prepared.finish(log.clock).unwrap(), wal);
        wal.len()
    };
    let check = |home: &Home| {
        assert_eq!(home.branch(MAIN).unwrap().head(), head);
        let mut tx = home.begin(MAIN, None).unwrap();
        for &(block, child) in &owners {
            assert_eq!(
                tx.get(block, SELECTED).unwrap(),
                Some(vec![Value::UInt(child.slot()); 6])
            );
        }
        for (i, &part) in ids.iter().enumerate() {
            let fields = if i < (SPARSE * scale / 10) as usize {
                4
            } else {
                5
            };
            let sum = i as u64 * fields + u64::from(i == 0);
            assert_eq!(
                tx.get(part, OUTPUT).unwrap(),
                Some(vec![Value::UInt(sum); 5])
            );
        }
    };
    let replay = open();
    check(&replay);
    for _ in 0..checkpoints {
        replay.checkpoint().unwrap();
    }
    drop(replay);
    let (cold, read) = allocations_during(open);
    eprintln!("scale={scale} reopen={read:?}");
    check(&cold);
    let ((block, child), part) = (owners[0], ids[0]);
    cold.act(MAIN, |tx| {
        tx.put(child, KEY, vec![Value::text("!")])?;
        tx.put(part, SchemaAspectId::new(124), vec![Value::UInt(7)])
    })
    .unwrap();
    let mut tx = cold.begin(MAIN, None).unwrap();
    assert_eq!(
        tx.get(block, SELECTED).unwrap(),
        Some(vec![Value::UInt(0); 6])
    );
    assert_eq!(tx.get(part, OUTPUT).unwrap(), Some(vec![Value::UInt(8); 5]));
    Cost {
        commit,
        peak,
        reopen: read,
        wal: bytes,
    }
}

#[test]
fn indexed_batch_survives_power_loss() {
    run(1, 1);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "release placement scaling")]
fn large_indexed_batch_survives_power_loss() {
    let small = run(1, 1);
    for n in [10, 100] {
        let later = run(1, n);
        assert!(later.commit.bytes * 10 <= small.commit.bytes * 11);
        assert!(later.commit.count * 10 <= small.commit.count * 11);
        assert!(later.peak * 10 <= small.peak * 11);
        assert!(later.reopen.bytes * 10 <= small.reopen.bytes * 11);
        assert!(later.reopen.count * 10 <= small.reopen.count * 11);
    }
    let large = run(10, 10);
    // Ten times the changed data. Allow 10% overhead per unit.
    assert!(large.commit.bytes <= small.commit.bytes * 11);
    assert!(large.commit.count <= small.commit.count * 11);
    assert!(large.peak <= small.peak * 11);
    // Linear growth alone also admits repeated merge buffers and a second
    // full settlement graph. Bound both total requests and live storage.
    assert!(large.commit.bytes < 8_000_000_000, "{:?}", large.commit);
    assert!(
        large.peak < 1_300_000_000,
        "live commit bytes {}",
        large.peak
    );
    assert!(large.wal <= small.wal * 11);
    // Opening only the checkpoint metadata is constant work.
    assert!(large.reopen.bytes * 10 <= small.reopen.bytes * 11);
    assert!(large.reopen.count * 10 <= small.reopen.count * 11);
}
