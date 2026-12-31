//! Derived outputs settle through `worth-signal` over the branch's one
//! paged row tree. A page that fails its checksum while settlement reads
//! it refuses the commit with the store's typed integrity error and leaves
//! every prior output as it was; what settlement read is fenced like the
//! action's own reads; forks share every page and settle their own outputs
//! alone.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::{fs, thread};

use cad_graph_court::slots::{flip_slot, slot_where};
use cad_graph_court::{
    allocations_during, body, clock, config, reader, schema, Body, Class, AREA, BOUNDS, READER,
    SCOPE,
};
use worth_authz::{FieldPolicy, RebacPolicy};
use worth_home::{CommitOutcome, ForkNote, Home};
use worth_id::{BranchId, EntityId, SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, ConflictReason, DerivedDecl, DerivedOutput, DurabilityPolicy, Error, Schema, Tx,
    MAIN,
};
use worth_store::{Error as StoreError, FsMedia, RamDisk, RamMedia};
use worth_value::Value;

const WIDE: TableId = TableId::new(20);
/// The owner every wide row of one cluster is disclosed with.
const OWNED: Class = Class {
    child: WIDE,
    owner: TableId::new(21),
    via: 20,
};
/// The input the action writes.
const WRITTEN: SchemaAspectId = SchemaAspectId::new(100);
/// The entity whose [`READ`] the product reads, when not its own.
const LINK: SchemaAspectId = SchemaAspectId::new(101);
/// The input only settlement reads.
const READ: SchemaAspectId = SchemaAspectId::new(102);
/// Derived: the product of both inputs.
const PRODUCT: SchemaAspectId = SchemaAspectId::new(103);
/// Entities between a product's own and the one it links to: more tree
/// entries than a leaf holds, so the linked input lives on a page of
/// fillers alone, which the action never loads.
const FILLERS: usize = 40;

fn directory(name: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("derived-settlement")
        .join(name);
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    directory
}

fn int(value: i64) -> Vec<Value> {
    vec![Value::Int(value)]
}

fn int_of(fields: Option<&[Value]>) -> i64 {
    match fields.and_then(|fields| fields.first()) {
        Some(Value::Int(value)) => *value,
        _ => 0,
    }
}

fn wide_schema(calls: Arc<AtomicUsize>) -> Schema {
    let open = [FieldPolicy::Open];
    let schema = Schema::builder()
        .table(WIDE)
        .table(OWNED.owner)
        .aspect(AspectDecl::fields(WRITTEN, WIDE, &open))
        .aspect(AspectDecl::fields(LINK, WIDE, &open))
        .aspect(AspectDecl::fields(READ, WIDE, &open))
        .aspect(AspectDecl::fields(PRODUCT, WIDE, &open))
        .policy(OWNED.inherited(RebacPolicy::new()));
    OWNED
        .declare(schema)
        .derived(DerivedDecl::tracked(PRODUCT, move |reads, entity| {
            let written = int_of(reads.get(entity, WRITTEN)?.as_deref());
            let source = reads.follow(entity, LINK, 0)?.unwrap_or(entity);
            let read = int_of(reads.get(source, READ)?.as_deref());
            // Counted once every read is in: a run cut short read nothing.
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(DerivedOutput::Inline(int(written * read)))
        }))
        .build()
        .expect("the wide schema is valid")
}

/// A wide row in `cluster`, owned by the cluster's one owner.
fn wide(tx: &mut Tx, cluster: u64) -> Result<EntityId, Error> {
    OWNED.create(tx, cluster, SCOPE)
}

fn open_wide(directory: &Path, calls: &Arc<AtomicUsize>) -> Result<Home, Error> {
    Home::open(
        FsMedia::open(directory).unwrap(),
        wide_schema(calls.clone()),
        config(&clock()).birth_key(super::paired_key()),
    )
    .map(|(home, _)| home)
}

fn read(
    home: &Home,
    branch: BranchId,
    entity: EntityId,
    aspect: SchemaAspectId,
) -> Result<i64, Error> {
    let row = home.view(branch, READER, None)?.get(entity, aspect)?;
    Ok(row.map_or(0, |row| match row.fields()[0].value() {
        Some(Value::Int(value)) => *value,
        _ => 0,
    }))
}

fn is_corrupt(error: &Error) -> bool {
    matches!(error, Error::Store(StoreError::Corrupt { .. }))
}

#[test]
fn a_page_failing_its_check_during_derived_settlement_refuses_the_commit_and_keeps_every_output() {
    let directory = directory("damaged-input-page");
    let calls = Arc::new(AtomicUsize::new(0));
    let (entity, source) = {
        let home = open_wide(&directory, &calls).unwrap();
        home.act(MAIN, reader).unwrap();
        let (pair, _) = home
            .act(MAIN, |tx| {
                let mut rows: Vec<EntityId> = (0..FILLERS + 2)
                    .map(|_| wide(tx, 1))
                    .collect::<Result<_, _>>()?;
                rows.sort();
                let (entity, rest) = rows.split_first().ok_or(Error::Corrupt("missing entity"))?;
                let (source, fillers) =
                    rest.split_last().ok_or(Error::Corrupt("missing source"))?;
                let (entity, source) = (*entity, *source);
                tx.put(entity, WRITTEN, int(1))?;
                for &filler in fillers {
                    tx.put(filler, WRITTEN, int(0))?;
                }
                tx.put(source, READ, int(10))?;
                tx.put(entity, LINK, vec![Value::Entity(source)])?;
                Ok((entity, source))
            })
            .unwrap();
        home.checkpoint().unwrap();
        pair
    };
    let damaged = slot_where(&directory, || {
        open_wide(&directory, &calls).is_ok_and(|home| {
            read(&home, MAIN, entity, WRITTEN).is_ok()
                && read(&home, MAIN, source, READ).is_err_and(|error| is_corrupt(&error))
        })
    })
    .expect("a page holds the settlement-only input and not the written one");

    flip_slot(&directory, damaged);
    let home = open_wide(&directory, &calls).unwrap();
    let produced = calls.load(Ordering::SeqCst);
    let mut acted = false;
    let refused = home
        .act(MAIN, |tx| {
            tx.put(entity, WRITTEN, int(2))?;
            acted = true;
            Ok(())
        })
        .expect_err("settlement reads the damaged page");
    assert!(
        acted,
        "the action's own reads never reached the damaged page"
    );
    assert!(is_corrupt(&refused), "{refused:?}");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        produced,
        "no producer ran on a partly read snapshot"
    );
    drop(home);

    flip_slot(&directory, damaged);
    let home = open_wide(&directory, &calls).unwrap();
    assert_eq!(
        read(&home, MAIN, entity, WRITTEN).unwrap(),
        1,
        "nothing was appended"
    );
    assert_eq!(
        read(&home, MAIN, entity, PRODUCT).unwrap(),
        10,
        "the prior output stands"
    );
    home.act(MAIN, |tx| tx.put(entity, WRITTEN, int(2)))
        .unwrap();
    assert_eq!(read(&home, MAIN, entity, PRODUCT).unwrap(), 20);
}

#[test]
fn an_input_only_settlement_read_refuses_the_commit_when_it_changed_meanwhile() {
    let calls = Arc::new(AtomicUsize::new(0));
    let home = Home::open(
        RamMedia::new(&RamDisk::new()),
        wide_schema(calls),
        config(&clock()),
    )
    .unwrap()
    .0;
    home.act(MAIN, reader).unwrap();
    let (entity, _) = home
        .act(MAIN, |tx| {
            let entity = wide(tx, 1)?;
            tx.put(entity, WRITTEN, int(0))?;
            tx.put(entity, READ, int(10))?;
            Ok(entity)
        })
        .unwrap();
    // The output stays 0 under this write, so only the fenced read of
    // `READ` can notice that the stale action's 2 × 10 is superseded.
    let mut stale = home.begin(MAIN, None).unwrap();
    stale.put(entity, WRITTEN, int(2)).unwrap();
    home.act(MAIN, |tx| tx.put(entity, READ, int(20))).unwrap();

    match home.commit(stale) {
        CommitOutcome::ProvenNoEffect(Error::Conflict(reason)) => {
            assert_eq!(reason, ConflictReason::ReadSetChanged);
        }
        other => panic!("a product of a superseded input must not publish: {other:?}"),
    }
    assert_eq!(read(&home, MAIN, entity, PRODUCT).unwrap(), 0);
    home.act(MAIN, |tx| tx.put(entity, WRITTEN, int(2)))
        .unwrap();
    assert_eq!(read(&home, MAIN, entity, PRODUCT).unwrap(), 40);
}

fn ram_home(calls: &Arc<AtomicUsize>, bodies: u64) -> (Home, Body) {
    let home = Home::open(
        RamMedia::new(&RamDisk::new()),
        schema(calls.clone()),
        config(&clock()),
    )
    .unwrap()
    .0;
    home.act(MAIN, reader).unwrap();
    let built: Vec<Body> = (0..bodies)
        .map(|cluster| home.act(MAIN, |tx| body(tx, cluster, 40)).unwrap().0)
        .collect();
    (home, built[0].clone())
}

/// A box `width` wide and one deep: its area is `width`.
fn strip(width: i64) -> Vec<Value> {
    [0, 0, 0, width, 1, 1].into_iter().map(Value::Int).collect()
}

#[test]
fn a_fork_burst_shares_every_page_and_settles_each_branch_alone() {
    const BURST: usize = 16;
    // On files: an in-memory disk reallocates its whole log on append.
    let fork_cost = |bodies| {
        // Filesystem path allocations must cost the same for both samples.
        let directory = directory(&format!("fork-cost-{bodies:02}"));
        let (home, _) = Home::open(
            FsMedia::open(&directory).unwrap(),
            schema(Arc::new(AtomicUsize::new(0))),
            config(&clock()),
        )
        .unwrap();
        home.act(MAIN, reader).unwrap();
        // Vary only the row count. Extra commits also change the length
        // of the staging filenames allocated by FsMedia.
        home.act(MAIN, |tx| {
            for cluster in 0..bodies {
                body(tx, cluster, 40)?;
            }
            Ok(())
        })
        .unwrap();
        home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap();
        allocations_during(|| {
            home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
                .unwrap()
        })
        .1
    };
    let (small, large) = (fork_cost(1), fork_cost(40));
    assert_eq!(
        small, large,
        "a fork costs the same over forty times the rows: {small:?} vs {large:?}"
    );

    let calls = Arc::new(AtomicUsize::new(0));
    let (home, shared) = ram_home(&calls, 4);
    let face = shared.faces[0];
    let original = read(&home, MAIN, face, AREA).unwrap();
    let forks: Vec<BranchId> = (0..BURST)
        .map(|_| {
            home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
                .unwrap()
        })
        .collect();
    let produced = calls.load(Ordering::SeqCst);
    let receipts: Vec<_> = thread::scope(|scope| {
        let workers: Vec<_> = forks
            .iter()
            .enumerate()
            .map(|(at, fork)| {
                let home = &home;
                scope.spawn(move || {
                    home.act(*fork, |tx| tx.put(face, BOUNDS, strip(at as i64 + 1)))
                        .unwrap()
                        .1
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect()
    });

    assert_eq!(
        calls.load(Ordering::SeqCst) - produced,
        BURST,
        "each branch settled its one output once"
    );
    let mut commits: Vec<_> = receipts.iter().map(|receipt| receipt.commit()).collect();
    for (receipt, fork) in receipts.iter().zip(&forks) {
        assert_eq!(receipt.branch(), Some(*fork));
    }
    commits.sort();
    commits.dedup();
    assert_eq!(commits.len(), BURST, "every branch committed its own head");
    for (at, fork) in forks.iter().enumerate() {
        assert_eq!(
            read(&home, *fork, face, AREA).unwrap(),
            at as i64 + 1,
            "branch {at} sees exactly its own output"
        );
    }
    assert_eq!(
        read(&home, MAIN, face, AREA).unwrap(),
        original,
        "no fork's output leaked into main"
    );
}
