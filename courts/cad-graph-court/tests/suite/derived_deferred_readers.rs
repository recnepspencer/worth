//! A reopened output whose reads sit on a page that cannot be loaded is
//! deferred, its materialized row standing. When a commit changes an
//! output it read, it settles in that same commit, in the wave after its
//! supplier. The commit never publishes it stale.

mod keyed_child;

use std::fs;
use std::path::{Path, PathBuf};

use cad_graph_court::slots::{flip_slot, slot_where};
use cad_graph_court::{clock, config, reader, Class, READER, SCOPE};
use worth_authz::{FieldPolicy, RebacPolicy};
use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, CausalBudget, CausalField, DerivedDecl, DerivedOutput, Error, Schema, MAIN,
};
use worth_store::{Error as StoreError, FsMedia};
use worth_value::Value;

const ITEM: TableId = TableId::new(21);
/// Every item of the court's one cluster is disclosed with its owner.
const OWNED: Class = Class {
    child: ITEM,
    owner: TableId::new(22),
    via: 21,
};
const VALUE: SchemaAspectId = SchemaAspectId::new(110);
/// The item whose scaled value this one copies.
const SOURCE: SchemaAspectId = SchemaAspectId::new(111);
/// The item whose `VALUE` this one falls back to.
const FALLBACK: SchemaAspectId = SchemaAspectId::new(112);
/// Derived: twice `VALUE`.
const DOUBLED: SchemaAspectId = SchemaAspectId::new(113);
/// Copy the positive scaled value or use the fallback.
const COPIED: SchemaAspectId = SchemaAspectId::new(114);
const NOTE: SchemaAspectId = SchemaAspectId::new(117);
/// Items between the copier and its fallback: more tree entries than a
/// leaf holds, so the fallback's row lives on a page of fillers alone.
const FILLERS: usize = 120;

fn int(value: i64) -> Vec<Value> {
    vec![Value::Int(value)]
}

fn int_of(fields: Option<&[Value]>) -> i64 {
    match fields.and_then(|fields| fields.first()) {
        Some(Value::Int(value)) => *value,
        _ => 0,
    }
}

#[derive(Clone, Copy)]
enum CopyFrom {
    Point,
    Cluster,
    Chain,
}

fn items(mode: CopyFrom) -> Schema {
    let open = [FieldPolicy::Open];
    let mut builder = (Schema::builder().table(ITEM).table(OWNED.owner))
        .policy(OWNED.inherited(RebacPolicy::new()));
    builder = OWNED.declare(builder);
    for aspect in [VALUE, SOURCE, FALLBACK, COPIED, NOTE] {
        builder = builder.aspect(AspectDecl::fields(aspect, ITEM, &open));
    }
    let mut input = VALUE;
    let steps: &[SchemaAspectId] = match mode {
        CopyFrom::Chain => &[DOUBLED, SchemaAspectId::new(115), SchemaAspectId::new(116)],
        CopyFrom::Point | CopyFrom::Cluster => &[DOUBLED],
    };
    for &output in steps {
        builder = builder
            .aspect(AspectDecl::fields(output, ITEM, &open))
            .derived(DerivedDecl::tracked(output, move |reads, entity| {
                // Each step checks its own row, so all steps on the
                // damaged page defer together during hydration.
                if matches!(mode, CopyFrom::Chain) && reads.follow(entity, SOURCE, 0)?.is_some() {
                    return Ok(DerivedOutput::Inline(int(0)));
                }
                let value = int_of(reads.get(entity, input)?.as_deref());
                Ok(DerivedOutput::Inline(int(value * 2)))
            }));
        input = output;
    }
    builder
        .derived(DerivedDecl::tracked(COPIED, move |reads, entity| {
            let Some(source) = reads.follow(entity, SOURCE, 0)? else {
                return Ok(DerivedOutput::Inline(int(0)));
            };
            let scaled = int_of(reads.get(source, input)?.as_deref());
            if scaled > 0 {
                return Ok(DerivedOutput::Inline(int(scaled)));
            }
            let fallback = reads.follow(entity, FALLBACK, 0)?.unwrap_or(entity);
            let mut value = int_of(reads.get(fallback, VALUE)?.as_deref());
            if matches!(mode, CopyFrom::Cluster) {
                // Keep the fallback as a floor for the cluster maximum.
                reads.scan_cluster(1, VALUE, |_, fields| {
                    value = value.max(int_of(Some(fields)));
                })?;
            }
            Ok(DerivedOutput::Inline(int(value)))
        }))
        .build()
        .expect("the item schema is valid")
}

fn directory(name: &str) -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("derived-deferred-readers")
        .join(name)
}

fn read(home: &Home, entity: EntityId, aspect: SchemaAspectId) -> Result<i64, Error> {
    let row = home.view(MAIN, READER, None)?.get(entity, aspect)?;
    Ok(row.map_or(0, |row| match row.fields()[0].value() {
        Some(Value::Int(value)) => *value,
        _ => 0,
    }))
}

fn check_deferred(
    view: &worth_relational::ReadView,
    source: EntityId,
    copier: EntityId,
    budget: CausalBudget,
) {
    let why = view.why_derived(copier, COPIED, budget);
    let impact = view.impact(source, DOUBLED, budget);
    assert!(
        matches!(why, Err(Error::Store(StoreError::Corrupt { .. }))),
        "{why:?}"
    );
    assert!(
        matches!(impact, Err(Error::Store(StoreError::Corrupt { .. }))),
        "{impact:?}"
    );
    // The fault follows the affected path, including its earlier hops.
    assert!(matches!(
        view.impact(source, VALUE, budget),
        Err(Error::Store(StoreError::Corrupt { .. }))
    ));
    let independent = view.why_derived(source, DOUBLED, budget).unwrap().unwrap();
    assert_eq!(independent.edges, [((source, DOUBLED), (source, VALUE))]);
}

const BUDGET: CausalBudget = CausalBudget {
    max_nodes: 10,
    max_depth: 3,
};

fn reopen_damaged(name: &str, mode: CopyFrom) -> (Home, EntityId, EntityId) {
    let (home, source, copier, _) = reopen_damaged_slot(name, mode);
    (home, source, copier)
}

fn reopen_damaged_slot(name: &str, mode: CopyFrom) -> (Home, EntityId, EntityId, u64) {
    let answer = |home: &Home, copier| read(home, copier, COPIED);
    reopen_damaged_with(&directory(name), || items(mode), answer)
}

/// Reopens a home whose fallback row alone sits on a damaged page. The
/// fallback's 7 reached `answer` before, and nothing of it is lost: the
/// slot answered last holds it again once flipped back.
fn reopen_damaged_with(
    directory: &Path,
    schema: impl Fn() -> Schema,
    answer: impl Fn(&Home, EntityId) -> Result<i64, Error>,
) -> (Home, EntityId, EntityId, u64) {
    let _ = fs::remove_dir_all(directory);
    fs::create_dir_all(directory).unwrap();
    let open = || {
        Home::open(
            FsMedia::open(directory).unwrap(),
            schema(),
            config(&clock()),
        )
        .map(|(home, _)| home)
    };
    let (source, copier, fallback) = {
        let home = open().unwrap();
        home.act(MAIN, reader).unwrap();
        let (items, _) = home
            .act(MAIN, |tx| {
                // Space the rows apart in tree order regardless of the Home's birth key.
                let mut rows = (0..FILLERS + 3)
                    .map(|_| OWNED.create(tx, 1, SCOPE))
                    .collect::<Result<Vec<_>, _>>()?;
                rows.sort_unstable();
                let (source, copier, fallback) = (rows[0], rows[1], rows[FILLERS + 2]);
                tx.put(source, VALUE, int(0))?;
                tx.put(copier, SOURCE, vec![Value::Entity(source)])?;
                tx.put(fallback, VALUE, int(7))?;
                tx.put(copier, FALLBACK, vec![Value::Entity(fallback)])?;
                Ok((source, copier, fallback))
            })
            .unwrap();
        assert_eq!(answer(&home, items.1).unwrap() % 1_000, 7);
        home.checkpoint().unwrap();
        items
    };
    let damaged = slot_where(directory, || {
        open().is_ok_and(|home| {
            read(&home, source, VALUE).is_ok()
                && answer(&home, copier).is_ok()
                && read(&home, fallback, VALUE)
                    .is_err_and(|error| matches!(error, Error::Store(StoreError::Corrupt { .. })))
        })
    })
    .expect("a page holds the fallback's row alone");
    flip_slot(directory, damaged);

    (open().unwrap(), source, copier, damaged)
}

#[test]
fn a_view_that_deferred_a_reader_answers_once_its_page_loads_again() {
    let name = "healed-page";
    let (home, source, copier, slot) = reopen_damaged_slot(name, CopyFrom::Point);
    let view = home.view(MAIN, READER, None).unwrap();
    check_deferred(&view, source, copier, BUDGET);
    flip_slot(&directory(name), slot);
    assert_eq!(
        view.impact(source, DOUBLED, BUDGET).unwrap().derived,
        [(copier, COPIED)]
    );
}

#[test]
fn a_hidden_intermediate_cannot_conceal_a_disclosed_deferred_reader() {
    let (home, source, copier) = reopen_damaged("hidden-hop", CopyFrom::Point);
    let view = home.view(MAIN, READER, None).unwrap();
    assert_eq!(read(&home, copier, COPIED).unwrap(), 7);
    // The facade exposes VALUE and COPIED but no field for DOUBLED.
    let project = |_, aspect| (aspect != DOUBLED).then_some(aspect);
    let root = CausalField::new(VALUE, &project);
    let shallow = view
        .impact(
            source,
            CausalField::new(VALUE, &project),
            CausalBudget {
                max_depth: 0,
                ..BUDGET
            },
        )
        .unwrap();
    assert!(shallow.derived.is_empty() && !shallow.truncated);
    // COPIED remains disclosed even if the facade has no field for it.
    let only_root = |_, aspect| (aspect == DOUBLED).then_some(aspect);
    let direct = view.impact(source, CausalField::new(DOUBLED, &only_root), BUDGET);
    assert!(
        matches!(direct, Err(Error::Store(StoreError::Corrupt { .. }))),
        "{direct:?}"
    );
    let answer = view.impact(source, root, BUDGET);
    assert!(
        matches!(answer, Err(Error::Store(StoreError::Corrupt { .. }))),
        "{answer:?}"
    );
}

#[test]
fn one_projected_node_can_follow_three_unprojected_producers() {
    let (home, source, _) = reopen_damaged("three-hops", CopyFrom::Chain);
    let view = home.view(MAIN, READER, None).unwrap();
    let project = |_, aspect| [VALUE, COPIED].contains(&aspect).then_some(aspect);
    let budget = CausalBudget {
        max_depth: 4,
        max_nodes: 1,
    };
    // The first two hops must be readable without touching the copier.
    let shallow = view
        .impact(
            source,
            CausalField::new(VALUE, &project),
            CausalBudget {
                max_depth: 2,
                ..budget
            },
        )
        .unwrap();
    assert!(shallow.derived.is_empty() && !shallow.truncated);
    let result = view.impact(source, CausalField::new(VALUE, &project), budget);
    assert!(
        matches!(result, Err(Error::Store(StoreError::Corrupt { .. }))),
        "{result:?}"
    );
}

#[test]
fn a_deferred_cluster_scan_faults_only_for_the_part_it_reads() {
    let (home, source, copier) = reopen_damaged("range-part", CopyFrom::Cluster);
    let view = home.view(MAIN, READER, None).unwrap();
    // The copier reads its own FALLBACK pointer, never the source's.
    assert_eq!(
        view.impact(source, FALLBACK, BUDGET).unwrap(),
        worth_relational::ImpactReport {
            derived: vec![],
            invariants: vec![],
            truncated: false,
        }
    );
    // The copier's own VALUE reaches the deferred reader only by scan.
    assert!(matches!(
        view.impact(copier, VALUE, BUDGET),
        Err(Error::Store(StoreError::Corrupt { .. }))
    ));
}

#[test]
fn a_deferred_reader_of_a_changed_output_settles_in_the_commit_that_changed_it() {
    // The reopen cannot check the copier's fallback read, so it defers the
    // copier; the source's output changing wakes it in the same commit,
    // and it no longer reads the damaged page.
    let (home, source, copier) = reopen_damaged("deferred-reader", CopyFrom::Point);
    let budget = BUDGET;
    assert_eq!(read(&home, copier, COPIED).unwrap(), 7);
    let view = home.view(MAIN, READER, None).unwrap();
    check_deferred(&view, source, copier, budget);
    drop(view);
    let (_, receipt) = home
        .act(MAIN, |tx| tx.put(source, VALUE, int(5)))
        .expect("the commit settles without the damaged page");
    assert_eq!(read(&home, source, DOUBLED).unwrap(), 10);
    assert_eq!(
        read(&home, copier, COPIED).unwrap(),
        10,
        "the deferred copier saw the new source in the same commit"
    );
    let report = receipt.derived();
    assert_eq!(
        (report.phases, report.settlement_waves),
        (1, 2),
        "{report:?}"
    );
    let view = home.view(MAIN, READER, None).unwrap();
    let tree = view.why_derived(copier, COPIED, budget).unwrap().unwrap();
    assert!(tree.edges.contains(&((copier, COPIED), (source, DOUBLED))));
    assert_eq!(
        view.impact(source, DOUBLED, budget).unwrap().derived,
        [(copier, COPIED)]
    );
    drop(view);
    let (_, unrelated) = home
        .act(MAIN, |tx| tx.put(source, FALLBACK, int(0)))
        .expect("a later commit");
    assert_eq!(
        unrelated.derived().evaluated,
        0,
        "nothing was left to settle: {:?}",
        unrelated.derived()
    );
}

#[test]
fn checkpointed_deferred_reads_are_retried_even_on_an_unrelated_edit() {
    let name = "deferred-checkpoint";
    let (home, source, copier, slot) = reopen_damaged_slot(name, CopyFrom::Point);
    // Removing the zero source VALUE leaves DOUBLED at 0, hydrating the
    // copier's cone and recording its deferred fault without waking it.
    home.act(MAIN, |tx| tx.remove(source, VALUE)).unwrap();
    check_deferred(
        &home.view(MAIN, READER, None).unwrap(),
        source,
        copier,
        BUDGET,
    );
    home.checkpoint().unwrap();
    drop(home);
    // Admission retries the damaged input even if no callback needs to run.
    // Count reads of that slot during the edit, excluding open and the view.
    let media = super::cold_derived::CountSlots {
        inner: FsMedia::open(directory(name)).unwrap(),
        slots: std::sync::Arc::new([slot].into()),
        loads: Default::default(),
    };
    let loads = media.loads.clone();
    let (cold, _) = Home::open(media, items(CopyFrom::Point), config(&clock())).unwrap();
    let before = loads.load(std::sync::atomic::Ordering::SeqCst);
    let (_, receipt) = cold.act(MAIN, |tx| tx.put(source, NOTE, int(1))).unwrap();
    assert!(
        loads.load(std::sync::atomic::Ordering::SeqCst) > before,
        "the cold head skipped admission"
    );
    assert_eq!(receipt.derived().evaluated, 0);
    assert_eq!(read(&cold, copier, COPIED).unwrap(), 7);
    check_deferred(
        &cold.view(MAIN, READER, None).unwrap(),
        source,
        copier,
        BUDGET,
    );
}
