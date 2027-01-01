//! A sheet reads several aspects of each indexed cell. A directory lookup
//! belongs to the snapshot, while each requested field is a separate read.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_authz::{Ability, FieldPolicy, RebacPolicy};
use worth_home::{ForkNote, Home};
use worth_id::{EntityId, HomeId, SchemaAspectId};
use worth_relational::{
    aspect_key, directory_key, AspectDecl, DerivedDecl, DerivedOutput, DirectoryRow,
    DurabilityPolicy, IndexDecl, IndexQuery, LoggedDelta, RefOp, RootDelta, RowKey, Schema, MAIN,
};
use worth_store::{RamDisk, RamMedia, Store, StoreConfig};
use worth_value::{decode_admitted, encode_column, DecodeBudget, Value};

use super::co_disclosure_world::{int, tables, CELL, CELLS, HIDDEN, POINTS, SCANNED, SUM, TITLE};
use super::fixture::{admit, clock, open, principal, SCOPE};

const SPAN: SchemaAspectId = SchemaAspectId::new(95);
const WIDTH: u32 = 8;
const CLUSTER: u64 = 7;

fn field(i: u32) -> SchemaAspectId {
    SchemaAspectId::new(100 + i)
}

fn schema(calls: Arc<AtomicUsize>) -> Schema {
    let reader = DerivedDecl::tracked(SUM, move |reads, sheet| {
        calls.fetch_add(1, Ordering::Relaxed);
        let width = match reads.get(sheet, TITLE)?.as_deref() {
            Some([Value::Int(n)]) => u32::try_from(*n).unwrap(),
            _ => return Ok(DerivedOutput::Absent),
        };
        let mut cells = reads.probe_owned(sheet, SPAN, IndexQuery::Stab(Value::Int(5)))?;
        cells.extend(reads.follow(sheet, SCANNED, 0)?);
        let mut sum = 0;
        // Interleave rows so remembering just the last placement won't suffice.
        for i in 0..width {
            for &cell in &cells {
                if let Some([Value::Int(value)]) = reads.get(cell, field(i % WIDTH))?.as_deref() {
                    sum += value;
                }
            }
        }
        Ok(DerivedOutput::Inline(int(sum)))
    })
    .reads_indexes();
    let mut builder = CELLS
        .declare(tables())
        .policy(CELLS.inherited(RebacPolicy::new()))
        .aspect(AspectDecl::fields(SPAN, CELL, &[FieldPolicy::Open; 2]))
        .index(IndexDecl::Interval {
            aspect: SPAN,
            low: 0,
            high: 1,
        })
        .partition_index(SPAN, POINTS);
    for i in 0..WIDTH {
        builder = builder.aspect(AspectDecl::field(field(i), CELL, FieldPolicy::Open));
    }
    builder.derived(reader).build().unwrap()
}

fn seed(home: &Home, count: usize) -> Vec<EntityId> {
    home.act(MAIN, |tx| {
        let mut cells = Vec::new();
        for _ in 0..count {
            let cell = CELLS.create(tx, CLUSTER, SCOPE)?;
            tx.put(cell, POINTS, vec![Value::Entity(CELLS.owner_of(CLUSTER))])?;
            tx.put(cell, SPAN, vec![Value::Int(1), Value::Int(9)])?;
            for i in 0..WIDTH {
                tx.put(cell, field(i), int(1))?;
            }
            cells.push(cell);
        }
        Ok(cells)
    })
    .unwrap()
    .0
}

fn shown(home: &Home, sheet: EntityId) -> Vec<Value> {
    home.begin(MAIN, None)
        .unwrap()
        .get(sheet, SUM)
        .unwrap()
        .unwrap()
}

// The last transaction only writes the sheet. Its region forces an explicit
// settlement. Each cell key is full-length because it follows an ownership
// edge or a directory key in another cluster. Omit the outer column tag.
fn occurrences(record: &[u8], key: RowKey) -> usize {
    let column = encode_column(&key).unwrap();
    let body = &column.as_bytes()[8..];
    record.windows(body.len()).filter(|w| *w == body).count()
}

// The hashed commit column excludes derived replacements. Re-encode a
// scratch copy with just that column to isolate the explicit settlement.
fn settlement_bytes(record: &[u8]) -> usize {
    let mut logged = decode_admitted::<LoggedDelta>(record, DecodeBudget::STORED).unwrap();
    assert_eq!(encode_column(&logged).unwrap().as_bytes(), record);
    let RootDelta::Transaction { ops, .. } = &mut logged.delta else {
        panic!("expected a transaction");
    };
    let [RefOp::PublishCommit(commit)] = ops.as_mut_slice() else {
        panic!("expected one commit");
    };
    *commit = commit.column().unwrap().decode().unwrap().into();
    record.len() - encode_column(&logged).unwrap().as_bytes().len()
}

fn measure(width: u32) -> (usize, Vec<usize>) {
    let disk = RamDisk::new();
    let home = open(&disk, schema(Arc::default()), &clock());
    let cells = seed(&home, 32);
    let sheet = CELLS.owner_of(CLUSTER);
    home.act(MAIN, |tx| tx.put(sheet, TITLE, int(i64::from(width))))
        .unwrap();
    assert_eq!(shown(&home, sheet), int(32 * i64::from(width)));
    disk.crash();
    drop(home);
    let config = StoreConfig::new(HomeId::from_bytes([9; 16]));
    let (_store, recovery) = Store::open(RamMedia::new(&disk), config).unwrap();
    let record = recovery.records().last().unwrap().payload();
    let bytes = settlement_bytes(record);
    assert!(bytes > 0);
    let place = DirectoryRow {
        cluster: CLUSTER,
        scope: SCOPE,
    };
    let mut directories = Vec::new();
    for cell in cells {
        directories.push(occurrences(record, directory_key(cell)));
        // The ninth pass deliberately observes the first aspect again.
        let first = aspect_key(place, cell, field(0));
        assert_eq!(occurrences(record, first), 1);
    }
    (bytes, directories)
}

#[test]
fn indexed_field_passes_share_one_placement_per_cell_and_keep_repeated_field_reads() {
    let (single, one) = measure(1);
    let (many, all) = measure(WIDTH);
    let (again, repeated) = measure(WIDTH + 1);
    assert_eq!(one, [1; 32]);
    assert_eq!(all, one);
    assert_eq!(repeated, one);
    // The ninth pass keeps its 32 observations as references to the first
    // pass. Each cell may also repeat its ownership edge.
    assert!(
        (32 * 5..=32 * 10).contains(&(again - many)),
        "{many} -> {again}"
    );
    // Each extra access needs at most an ownership edge and a field
    // (two 59-byte stamped points), with room for framing.
    assert!(many - single <= 32 * 7 * 128, "{single} -> {many}");
}

#[test]
fn merged_and_rewound_field_reads_survive_wal_and_checkpoint_reopen() {
    let (disk, time) = (RamDisk::new(), clock());
    let calls = Arc::new(AtomicUsize::new(0));
    let schema = schema(calls.clone());
    let home = open(&disk, schema.clone(), &time);
    let cells = seed(&home, 3);
    let sheet = CELLS.owner_of(CLUSTER);
    home.act(MAIN, |tx| tx.put(sheet, TITLE, int(9))).unwrap();
    assert_eq!(shown(&home, sheet), int(27));
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(fork, |tx| tx.put(cells[0], field(0), int(4)))
        .unwrap();
    home.act(MAIN, |tx| tx.put(cells[1], field(7), int(3)))
        .unwrap();
    assert_eq!(shown(&home, sheet), int(29));
    home.merge_branch(MAIN, fork, &Default::default(), None)
        .unwrap();
    assert_eq!(shown(&home, sheet), int(35));
    disk.crash();
    drop(home);

    assert!(calls.swap(0, Ordering::Relaxed) > 0);
    let home = open(&disk, schema.clone(), &time);
    assert_eq!(shown(&home, sheet), int(35));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    home.undo(&home.branch_head(MAIN).unwrap(), None).unwrap();
    assert_eq!(shown(&home, sheet), int(29));
    home.branch_head(MAIN)
        .and_then(|head| home.redo(&head, &head, None))
        .unwrap();
    assert_eq!(shown(&home, sheet), int(35));
    home.checkpoint().unwrap();
    drop(home);

    calls.store(0, Ordering::Relaxed);
    let home = open(&disk, schema, &time);
    assert_eq!(shown(&home, sheet), int(35));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    let (_, edited) = home
        .act(MAIN, |tx| tx.put(cells[0], field(0), int(2)))
        .unwrap();
    assert_eq!(edited.derived().evaluated, 1);
    assert_eq!(shown(&home, sheet), int(31));
    let (_, deleted) = home.act(MAIN, |tx| tx.delete(cells[0])).unwrap();
    assert_eq!(deleted.derived().evaluated, 1);
    assert_eq!(shown(&home, sheet), int(20));
}

#[test]
fn a_reparented_cell_wakes_only_its_new_sheet() {
    let home = open(&RamDisk::new(), schema(Arc::default()), &clock());
    let cell = seed(&home, 2)[0];
    let sheet = CELLS.owner_of(CLUSTER);
    let other = CELLS.owner_of(8);
    home.act(MAIN, |tx| {
        tx.insert(other, 8, SCOPE)?;
        tx.put(other, TITLE, int(8))?;
        tx.put(sheet, TITLE, int(8))
    })
    .unwrap();
    let sums = || (shown(&home, sheet), shown(&home, other));
    assert_eq!(sums(), (int(16), int(0)));
    let (_, moved) = home
        .act(MAIN, |tx| {
            tx.delete(cell)?;
            tx.insert(cell, 8, SCOPE)?;
            CELLS.adopt(tx, cell, 8, SCOPE)?;
            tx.put(cell, POINTS, vec![Value::Entity(other)])?;
            tx.put(cell, SPAN, vec![Value::Int(1), Value::Int(9)])?;
            tx.put(cell, field(7), int(4))
        })
        .unwrap();
    assert_eq!(moved.derived().evaluated, 2);
    assert_eq!(sums(), (int(8), int(4)));
    let (_, edited) = home.act(MAIN, |tx| tx.put(cell, field(0), int(7))).unwrap();
    assert_eq!(edited.derived().evaluated, 1);
    assert_eq!(sums(), (int(8), int(11)));
}

#[test]
fn a_refused_foreign_read_preserves_the_same_disclosed_bytes_as_a_genuine_miss() {
    let twin = |present| {
        let home = open(&RamDisk::new(), schema(Arc::default()), &clock());
        let reader = principal(1);
        admit(&home, reader, SCOPE, &[Ability::Read]);
        let sheet = CELLS.owner_of(CLUSTER);
        seed(&home, 2);
        let foreign = EntityId::new(CELL, 4242, 0);
        home.act(MAIN, |tx| {
            if present {
                tx.insert(foreign, 8, HIDDEN)?;
                CELLS.adopt(tx, foreign, 8, HIDDEN)?;
                tx.put(foreign, POINTS, vec![Value::Entity(CELLS.owner_of(8))])?;
                tx.put(foreign, field(0), int(100))?;
                tx.put(foreign, field(7), int(200))?;
            }
            if !present {
                tx.put(sheet, SCANNED, vec![Value::Entity(foreign)])?;
            }
            tx.put(sheet, TITLE, int(9))
        })
        .unwrap();
        let disclosed = || {
            let view = home.view(MAIN, reader, None).unwrap();
            assert!(!view.exists(foreign).unwrap());
            let row = view.get(sheet, SUM).unwrap().unwrap();
            let value = row.field(0).unwrap().value().unwrap();
            assert_eq!(value, &Value::Int(18));
            encode_column(value).unwrap().into_vec()
        };
        let before = disclosed();
        if present {
            let refused = home.act(MAIN, |tx| {
                tx.put(sheet, SCANNED, vec![Value::Entity(foreign)])
            });
            assert!(matches!(
                refused,
                Err(worth_relational::Error::ProducerDefect {
                    defect: worth_relational::ProducerDefect::OutsideClass,
                    ..
                })
            ));
            assert_eq!(disclosed(), before);
            let (_, edited) = home
                .act(MAIN, |tx| tx.put(foreign, field(0), int(999)))
                .unwrap();
            assert_eq!(edited.derived().evaluated, 0);
            assert_eq!(disclosed(), before);
        }
        before
    };
    assert_eq!(twin(true), twin(false));
}
