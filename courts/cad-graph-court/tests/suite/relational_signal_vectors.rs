//! Conformance with the Lean model in
//! `proofs/lean/composition/relational_signal`, replayed against the real
//! composed stack rather than heap trees: range checks of a signal graph
//! over a paged tree in a `worth-store` store, fail-closed derived
//! settlement of a home on `FsMedia` whose damaged pages are real
//! checksum failures, and fork isolation of a home's branches.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use cad_graph_court::slots::{copy_home, flip_slot, slot_where};
use cad_graph_court::{clock, config, reader, READER, SCOPE};
use worth_authz::FieldPolicy;
use worth_exec::{CancellationToken, ExecutionBudget, ExecutionRequestPolicy, Work};
use worth_id::{BranchId, CommitSeq, EntityId, RecoveryEpoch, SchemaAspectId, Stamp, TableId};
use worth_ptree::{CountAndMaxStamp, Edit, PTree, Stamped};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DurabilityPolicy, Error, Home, Incoming, Outgoing,
    PageCodec, PagedTreeStore, Schema, MAIN,
};
use worth_signal::{AspectMask, Batch, FreshNode, Graph, RowChange};
use worth_store::{Error as StoreError, FsMedia, RamDisk, RamMedia, Store, StoreConfig};
use worth_value::Value;

const MODEL: &str = include_str!(
    "../../../../proofs/lean/composition/relational_signal/RelationalSignalComposition.lean"
);

/// One field of a vector entry: a number, a flag or a list of tuples.
#[derive(Debug)]
enum Field {
    Number(u64),
    Flag(bool),
    List(Vec<Vec<u64>>),
}

impl Field {
    fn number(&self) -> u64 {
        match self {
            Self::Number(number) => *number,
            other => panic!("expected a number, found {other:?}"),
        }
    }

    fn flag(&self) -> bool {
        match self {
            Self::Flag(flag) => *flag,
            other => panic!("expected a flag, found {other:?}"),
        }
    }

    fn tuples(&self) -> &[Vec<u64>] {
        match self {
            Self::List(entries) => entries,
            other => panic!("expected a list, found {other:?}"),
        }
    }

    fn numbers(&self) -> Vec<u64> {
        self.tuples().iter().map(|tuple| tuple[0]).collect()
    }
}

fn numbers(text: &str) -> Vec<u64> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|run| !run.is_empty())
        .map(|run| run.parse().expect("number"))
        .collect()
}

/// Splits `text` at commas outside brackets and parentheses.
fn top_level(text: &str) -> Vec<&str> {
    let (mut depth, mut start, mut parts) = (0_i32, 0, Vec::new());
    for (at, c) in text.char_indices() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(text[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(text[start..].trim());
    parts
}

fn field(text: &str) -> Field {
    match text {
        "true" => Field::Flag(true),
        "false" => Field::Flag(false),
        list if list.starts_with('[') => Field::List(
            top_level(&list[1..list.len() - 1])
                .into_iter()
                .filter(|entry| !entry.is_empty())
                .map(numbers)
                .collect(),
        ),
        number => Field::Number(number.parse().expect("number field")),
    }
}

/// The entries `⟨…⟩` of the Lean list definition `name`.
fn vector(name: &str) -> Vec<Vec<Field>> {
    let start = MODEL
        .find(&format!("def {name}"))
        .unwrap_or_else(|| panic!("model defines {name}"));
    let body = &MODEL[start..];
    let body = &body[..body.find("\n]").expect("vector end")];
    body.split('⟨')
        .skip(1)
        .map(|entry| {
            top_level(&entry[..entry.find('⟩').expect("entry end")])
                .into_iter()
                .map(field)
                .collect()
        })
        .collect()
}

/// A row of the paged tree: only the stamp of the commit that wrote it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Row(Stamp);

impl Stamped for Row {
    fn stamp(&self) -> Stamp {
        self.0
    }
}

impl PageCodec for Row {
    type Wire = u64;

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<u64, Error> {
        Ok(self.0.seq().get())
    }

    fn unwire(seq: u64, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(Self(stamp(seq)))
    }
}

fn stamp(seq: u64) -> Stamp {
    Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(seq))
}

type Paged = PagedTreeStore<u64, Row, CountAndMaxStamp>;
type PagedRows = PTree<u64, Row, CountAndMaxStamp, Paged>;

fn serial() -> Work {
    Work::new(
        ExecutionRequestPolicy::Serial,
        ExecutionBudget::new(None, None),
        CancellationToken::never(),
    )
}

/// `rows` with `edits` applied at `seq`, flushed to store pages and read
/// back cold, so every later read loads and decodes real pages.
fn committed(rows: &PagedRows, seq: u64, writes: &[u64], removes: &[u64]) -> PagedRows {
    let edits = removes
        .iter()
        .map(|key| Edit::Remove(*key))
        .chain(writes.iter().map(|key| Edit::Put(*key, Row(stamp(seq)))));
    let flushed = rows.edit_batch(edits).unwrap().flush().unwrap();
    match flushed.root_handle() {
        Some(root) => PTree::from_cold_root(
            rows.store().clone(),
            *root,
            flushed.len(),
            flushed.summary(),
        ),
        None => flushed,
    }
}

#[test]
fn range_vector_replays_through_a_signal_graph_over_store_pages() {
    let cases = vector("rangeVector");
    assert_eq!(
        cases.len(),
        9,
        "the model's range cases were not all parsed"
    );
    for case in cases {
        let [absent, written, removed, lo, n, moved] = &case[..] else {
            panic!("a range case has six fields: {case:?}");
        };
        let (absent, written) = (absent.numbers(), written.numbers());
        // The model's commit writes over a removal of the same key.
        let removed: Vec<u64> = removed
            .numbers()
            .into_iter()
            .filter(|key| !written.contains(key))
            .collect();
        let (lo, high) = (lo.number(), lo.number() + n.number() - 1);
        let (store, _) = Store::open(
            RamMedia::new(&RamDisk::new()),
            StoreConfig::new(cad_graph_court::HOME),
        )
        .unwrap();
        let empty = PTree::new(Paged::new(store.pages().clone()));
        let mut graph = Graph::<u64, u64, Row, Paged>::new();
        let source = graph.add_source(empty.clone()).unwrap();
        let evaluations = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&evaluations);
        graph
            .add(FreshNode::new(move |reads| {
                counter.fetch_add(1, Ordering::Relaxed);
                reads.scan(source, &lo..=&high, |_, _| {})
            }))
            .unwrap();

        let present: Vec<u64> = (0..20).filter(|key| !absent.contains(key)).collect();
        let before = committed(&empty, 1, &present, &[]);
        let mut batch = Batch::new();
        batch.rows(
            source,
            before.clone(),
            present.iter().map(|key| RowChange::Written {
                key: *key,
                aspects: AspectMask::ALL,
            }),
        );
        graph.commit(stamp(1), batch).unwrap();
        graph.settle_eager(&serial()).unwrap();

        let after = committed(&before, 2, &written, &removed);
        let changes = written
            .iter()
            .map(|key| RowChange::Written {
                key: *key,
                aspects: AspectMask::ALL,
            })
            .chain(removed.iter().map(|key| RowChange::Removed { key: *key }));
        let mut batch = Batch::new();
        batch.rows(source, after.clone(), changes);
        graph.commit(stamp(2), batch).unwrap();
        let settled_once = evaluations.load(Ordering::Relaxed);
        graph.settle_eager(&serial()).unwrap();
        let rescanned = evaluations.load(Ordering::Relaxed) > settled_once;

        let summary = |rows: &PagedRows| rows.range_summary(&lo..=&high).unwrap();
        assert_eq!(
            summary(&after) != summary(&before),
            moved.flag(),
            "summary verdict for {case:?}"
        );
        assert_eq!(rescanned, moved.flag(), "rescan verdict for {case:?}");
    }
}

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
    let row = home.view(branch, READER)?.get(entity, aspect)?;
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

/// Filler entities after each reader: more rows than a leaf holds, so each
/// reader's rows sit on a page of their own.
const FILLERS: u64 = 20;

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
                    let reader = tx.create(TABLE, cluster, SCOPE)?;
                    tx.put(reader, VALUE, int(1))?;
                    readers.push(reader);
                    for _ in 0..FILLERS {
                        let filler = tx.create(TABLE, cluster, SCOPE)?;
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
    let cases = vector("faultVector");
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
    let cases = vector("forkVector");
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
        let fork = home.fork(MAIN, DurabilityPolicy::PowerLossDurable).unwrap();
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
