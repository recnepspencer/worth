//! The model's fault and fork vectors replayed against a home: fail-closed
//! derived settlement on `FsMedia` whose damaged pages are real checksum
//! failures, and fork isolation of a home's branches.

use std::fs;
use std::path::{Path, PathBuf};

use cad_graph_court::slots::{copy_home, flip_slot, slot_where};
use cad_graph_court::{clock, config, reader, READER, SCOPE};
use worth_authz::FieldPolicy;
use worth_home::{ForkNote, Home};
use worth_id::{BranchId, EntityId, SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DurabilityPolicy, Error, Schema, MAIN,
};
use worth_store::{Error as StoreError, FsMedia, RamDisk, RamMedia};
use worth_value::Value;

use super::{numbers, vector, MODEL};

const TABLE: TableId = TableId::new(30);
const VALUE: SchemaAspectId = SchemaAspectId::new(30);
/// Derived from `VALUE`: the model's `output v = 2 * v + 1`.
const OUTPUT: SchemaAspectId = SchemaAspectId::new(31);

fn int(value: i64) -> Vec<Value> {
    vec![Value::Int(value)]
}

fn vector_schema() -> Schema {
    let open = [FieldPolicy::Open];
    Schema::builder()
        .table(TABLE)
        .aspect(AspectDecl::fields(VALUE, TABLE, &open))
        .aspect(AspectDecl::fields(OUTPUT, TABLE, &open))
        .derived(DerivedDecl::new(OUTPUT, &[VALUE], |_, inputs| {
            let value = match inputs[0].and_then(|fields| fields.first()) {
                Some(Value::Int(value)) => *value,
                _ => 0,
            };
            Ok(DerivedOutput::Inline(int(2 * value + 1)))
        }))
        .build()
        .expect("the vector schema is valid")
}

fn read(
    home: &Home,
    branch: BranchId,
    entity: EntityId,
    aspect: SchemaAspectId,
) -> Result<u64, Error> {
    let row = home.view(branch, READER, None)?.get(entity, aspect)?;
    Ok(row.map_or(0, |row| match row.fields()[0].value() {
        Some(Value::Int(value)) => *value as u64,
        _ => 0,
    }))
}

fn directory(name: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("relational-signal-vectors")
        .join(name);
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    directory
}

fn open(directory: &Path) -> Result<Home, Error> {
    Home::open(
        FsMedia::open(directory).unwrap(),
        vector_schema(),
        config(&clock()),
    )
    .map(|(home, _)| home)
}

fn is_corrupt(error: &Error) -> bool {
    matches!(error, Error::Store(StoreError::Corrupt { .. }))
}

/// Filler entities after each reader: more tree entries than a leaf
/// holds, so no leaf spans two readers. The fixture names every entity,
/// since a minted id could fall anywhere in its cluster and leave two
/// readers a few rows apart.
const FILLERS: u64 = 40;

/// A checkpointed home whose readers, one per cluster, hold `VALUE` 1;
/// answers the readers and the page slot of each.
fn readers_home(directory: &Path, keys: &[u64]) -> Vec<(EntityId, u64)> {
    let readers: Vec<EntityId> = {
        let home = open(directory).unwrap();
        home.act(MAIN, reader).unwrap();
        let (readers, _) = home
            .act(MAIN, |tx| {
                let mut readers = Vec::new();
                for cluster in 1..=keys.len() as u64 {
                    let first = cluster * (FILLERS + 1);
                    let reader = EntityId::new(TABLE, first, 0);
                    tx.insert(reader, cluster, SCOPE)?;
                    tx.put(reader, VALUE, int(1))?;
                    readers.push(reader);
                    for after in 1..=FILLERS {
                        let filler = EntityId::new(TABLE, first + after, 0);
                        tx.insert(filler, cluster, SCOPE)?;
                        tx.put(filler, VALUE, int(0))?;
                    }
                }
                Ok(readers)
            })
            .unwrap();
        home.checkpoint().unwrap();
        readers
    };
    readers
        .iter()
        .map(|target| {
            let slot = slot_where(directory, || {
                open(directory).is_ok_and(|home| {
                    readers.iter().all(|other| {
                        let read = read(&home, MAIN, *other, VALUE);
                        match other == target {
                            true => read.is_err_and(|error| is_corrupt(&error)),
                            false => read.is_ok(),
                        }
                    })
                })
            })
            .expect("each reader's rows sit on a page of their own");
            (*target, slot)
        })
        .collect()
}

#[test]
fn fault_vector_replays_as_fail_closed_derived_settlements_on_damaged_pages() {
    let keys: Vec<u64> = numbers(&MODEL[MODEL.find("def readers").expect("readers")..])
        .into_iter()
        .take(4)
        .collect();
    let pristine = directory("pristine");
    let readers = readers_home(&pristine, &keys);
    let reader_of =
        |key: u64| readers[keys.iter().position(|at| *at == key).expect("a reader key")];
    let cases = vector(MODEL, "faultVector");
    assert_eq!(
        cases.len(),
        6,
        "the model's fault cases were not all parsed"
    );
    for (at, case) in cases.iter().enumerate() {
        let [writes, failing, accepted, outputs] = &case[..] else {
            panic!("a fault case has four fields: {case:?}");
        };
        let directory = directory(&format!("case-{at}"));
        copy_home(&pristine, &directory);
        let damaged: Vec<u64> = failing
            .numbers()
            .into_iter()
            .map(|key| reader_of(key).1)
            .collect();
        for slot in &damaged {
            flip_slot(&directory, *slot);
        }
        let settled = open(&directory).unwrap().act(MAIN, |tx| {
            for write in writes.tuples() {
                tx.put(reader_of(write[0]).0, VALUE, int(write[1] as i64))?;
            }
            Ok(())
        });
        assert_eq!(settled.is_ok(), accepted.flag(), "{case:?}: {settled:?}");
        if let Err(error) = &settled {
            assert!(is_corrupt(error), "{case:?}: {error:?}");
        }
        for slot in &damaged {
            flip_slot(&directory, *slot);
        }
        let home = open(&directory).unwrap();
        let shown: Vec<u64> = readers
            .iter()
            .map(|(reader, _)| read(&home, MAIN, *reader, OUTPUT).unwrap())
            .collect();
        assert_eq!(shown, outputs.numbers(), "{case:?}");
    }
}

#[test]
fn fork_vector_replays_as_isolated_branches_of_one_home() {
    const OFFSETS: u64 = 4;
    let cases = vector(MODEL, "forkVector");
    assert_eq!(cases.len(), 2, "the model's fork cases were not all parsed");
    for case in cases {
        let [writes, before, after] = &case[..] else {
            panic!("a fork case has three fields: {case:?}");
        };
        let home = Home::open(
            RamMedia::new(&RamDisk::new()),
            vector_schema(),
            config(&clock()),
        )
        .unwrap()
        .0;
        home.act(MAIN, reader).unwrap();
        // Model page `p` is cluster `p`; offset `o` its `o`-th entity.
        let (cells, _) = home
            .act(MAIN, |tx| {
                let mut cells = Vec::new();
                for page in 0..4 {
                    for offset in 0..OFFSETS {
                        let cell = tx.create(TABLE, page, SCOPE)?;
                        tx.put(cell, VALUE, int((10 * page + offset) as i64))?;
                        cells.push(cell);
                    }
                }
                Ok(cells)
            })
            .unwrap();
        let fork = home
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap();
        for write in writes.tuples() {
            let cell = cells[(OFFSETS * write[0] + write[1]) as usize];
            home.act(fork, |tx| tx.put(cell, VALUE, int(write[2] as i64)))
                .unwrap();
        }
        let values = |branch| -> Vec<u64> {
            cells
                .iter()
                .map(|cell| read(&home, branch, *cell, VALUE).unwrap())
                .collect()
        };
        assert_eq!(values(MAIN), before.numbers(), "{case:?}");
        assert_eq!(values(fork), after.numbers(), "{case:?}");
        let outputs: Vec<u64> = cells
            .iter()
            .map(|cell| read(&home, fork, *cell, OUTPUT).unwrap())
            .collect();
        let expected: Vec<u64> = after.numbers().iter().map(|value| 2 * value + 1).collect();
        assert_eq!(
            outputs, expected,
            "the fork settled its own outputs: {case:?}"
        );
    }
}
