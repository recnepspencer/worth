//! Spreadsheet-shaped derived outputs on one long-lived graph per branch:
//! producers read through pointers, through other outputs, down a branch
//! of their own choosing and over whole clusters, and a commit evaluates
//! exactly the producers whose recorded reads it touched — nothing for an
//! unrelated edit, nothing past an output that recomputes equal, nothing
//! after a reopen whose settled state still holds.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use cad_graph_court::{allocations_during, clock, config, reader, READER, SCOPE};
use worth_authz::FieldPolicy;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DerivedReads, Home, Receipt, Schema, Tx, Unproduced,
    MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

/// Plain cells: a value, and a pointer to another cell.
pub(super) const CELL: TableId = TableId::new(40);
pub(super) const VALUE: SchemaAspectId = SchemaAspectId::new(40);
pub(super) const POINTS: SchemaAspectId = SchemaAspectId::new(41);
/// Formulas: a pointer, a flag, a second pointer, and the result.
pub(super) const FORMULA: TableId = TableId::new(41);
pub(super) const TARGET: SchemaAspectId = SchemaAspectId::new(42);
const FLAG: SchemaAspectId = SchemaAspectId::new(43);
const OTHER: SchemaAspectId = SchemaAspectId::new(44);
pub(super) const RESULT: SchemaAspectId = SchemaAspectId::new(45);
/// Second stage of a chain: a pointer to a formula, and its result.
pub(super) const STAGE: TableId = TableId::new(42);
pub(super) const UPSTREAM: SchemaAspectId = SchemaAspectId::new(46);
pub(super) const STAGED: SchemaAspectId = SchemaAspectId::new(47);

pub(super) type Calls = Arc<AtomicUsize>;
type Formula = fn(&mut DerivedReads<'_, '_>, EntityId) -> Result<i64, Unproduced>;

pub(super) fn int(value: i64) -> Vec<Value> {
    vec![Value::Int(value)]
}

fn int_of(fields: Option<Arc<[Value]>>) -> i64 {
    match fields.as_deref().and_then(|fields| fields.first()) {
        Some(Value::Int(value)) => *value,
        _ => 0,
    }
}

fn counted(output: SchemaAspectId, calls: &Calls, formula: Formula) -> DerivedDecl {
    let calls = calls.clone();
    DerivedDecl::tracked(output, move |reads, entity| {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(DerivedOutput::Inline(int(formula(reads, entity)?)))
    })
}

/// The cells, formulas and stages, with `formula` computing `RESULT` and,
/// when given, `stage` computing `STAGED`.
pub(super) fn sheet(formula: (&Calls, Formula), stage: Option<(&Calls, Formula)>) -> Schema {
    let open = [FieldPolicy::Open];
    let mut schema = Schema::builder()
        .table(CELL)
        .table(FORMULA)
        .table(STAGE)
        .aspect(AspectDecl::fields(VALUE, CELL, &open))
        .aspect(AspectDecl::fields(POINTS, CELL, &open))
        .aspect(AspectDecl::fields(TARGET, FORMULA, &open))
        .aspect(AspectDecl::fields(FLAG, FORMULA, &open))
        .aspect(AspectDecl::fields(OTHER, FORMULA, &open))
        .aspect(AspectDecl::fields(RESULT, FORMULA, &open))
        .aspect(AspectDecl::fields(UPSTREAM, STAGE, &open))
        .aspect(AspectDecl::fields(STAGED, STAGE, &open))
        .derived(counted(RESULT, formula.0, formula.1));
    if let Some((calls, stage)) = stage {
        schema = schema.derived(counted(STAGED, calls, stage));
    }
    schema.build().expect("the sheet schema is valid")
}

pub(super) fn home(schema: Schema, disk: &RamDisk) -> Home {
    Home::open(RamMedia::new(disk), schema, config(&clock()))
        .expect("the sheet home opens")
        .0
}

/// Runs `action` on `MAIN` and answers the receipt.
fn edit(
    home: &Home,
    action: impl FnOnce(&mut Tx) -> Result<(), worth_relational::Error>,
) -> Receipt {
    home.act(MAIN, action).expect("the edit commits").1
}

pub(super) fn shown(home: &Home, entity: EntityId, aspect: SchemaAspectId) -> i64 {
    let row = home
        .view(MAIN, READER, None)
        .unwrap()
        .get(entity, aspect)
        .unwrap();
    row.map_or(0, |row| match row.fields()[0].value() {
        Some(Value::Int(value)) => *value,
        _ => 0,
    })
}

pub(super) fn cell(
    tx: &mut Tx,
    cluster: u64,
    value: i64,
) -> Result<EntityId, worth_relational::Error> {
    let cell = tx.create(CELL, cluster, SCOPE)?;
    tx.put(cell, VALUE, int(value))?;
    Ok(cell)
}

/// `RESULT = TARGET->VALUE`.
pub(super) fn chase(
    reads: &mut DerivedReads<'_, '_>,
    formula: EntityId,
) -> Result<i64, Unproduced> {
    match reads.follow(formula, TARGET, 0)? {
        Some(cell) => Ok(int_of(reads.get(cell, VALUE)?)),
        None => Ok(0),
    }
}

#[test]
fn a_pointer_chase_reevaluates_only_for_the_cell_it_points_at() {
    let calls = Calls::default();
    let home = home(sheet((&calls, chase), None), &RamDisk::new());
    let ((formula, b, c), _) = home
        .act(MAIN, |tx| {
            reader(tx)?;
            let (b, c) = (cell(tx, 1, 7)?, cell(tx, 2, 11)?);
            let formula = tx.create(FORMULA, 3, SCOPE)?;
            tx.put(formula, TARGET, vec![Value::Entity(b)])?;
            Ok((formula, b, c))
        })
        .unwrap();
    assert_eq!(shown(&home, formula, RESULT), 7);
    calls.store(0, Ordering::SeqCst);

    let unrelated = edit(&home, |tx| tx.put(c, VALUE, int(12)));
    println!("pointer chase, unrelated edit: {:?}", unrelated.derived());
    assert_eq!(calls.load(Ordering::SeqCst), 0, "editing C ran the formula");
    assert_eq!(unrelated.derived().evaluated, 0);

    let pointed = edit(&home, |tx| tx.put(b, VALUE, int(8)));
    println!("pointer chase, pointed-at edit: {:?}", pointed.derived());
    assert_eq!(
        (calls.load(Ordering::SeqCst), pointed.derived().evaluated),
        (1, 1)
    );
    assert_eq!(shown(&home, formula, RESULT), 8);

    // Repointing moves the dependency: B no longer matters, C does.
    edit(&home, |tx| tx.put(formula, TARGET, vec![Value::Entity(c)]));
    assert_eq!(shown(&home, formula, RESULT), 12);
    calls.store(0, Ordering::SeqCst);
    assert_eq!(
        edit(&home, |tx| tx.put(b, VALUE, int(9)))
            .derived()
            .evaluated,
        0
    );
    assert_eq!(
        edit(&home, |tx| tx.put(c, VALUE, int(13)))
            .derived()
            .evaluated,
        1
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(shown(&home, formula, RESULT), 13);
}

/// `RESULT = sign(TARGET->VALUE)`: most edits recompute it equal.
fn sign(reads: &mut DerivedReads<'_, '_>, formula: EntityId) -> Result<i64, Unproduced> {
    Ok(chase(reads, formula)?.signum())
}

/// `STAGED = UPSTREAM->RESULT * 100`, reading another output.
pub(super) fn scaled(reads: &mut DerivedReads<'_, '_>, stage: EntityId) -> Result<i64, Unproduced> {
    match reads.follow(stage, UPSTREAM, 0)? {
        Some(formula) => Ok(int_of(reads.get(formula, RESULT)?) * 100),
        None => Ok(0),
    }
}

#[test]
fn a_three_hop_chain_stops_where_the_middle_output_recomputes_equal() {
    let (middle, last) = (Calls::default(), Calls::default());
    let home = home(
        sheet((&middle, sign), Some((&last, scaled))),
        &RamDisk::new(),
    );
    let ((a, stage), _) = home
        .act(MAIN, |tx| {
            reader(tx)?;
            let a = cell(tx, 1, 5)?;
            let b = tx.create(FORMULA, 2, SCOPE)?;
            tx.put(b, TARGET, vec![Value::Entity(a)])?;
            let stage = tx.create(STAGE, 3, SCOPE)?;
            tx.put(stage, UPSTREAM, vec![Value::Entity(b)])?;
            Ok((a, stage))
        })
        .unwrap();
    assert_eq!(shown(&home, stage, STAGED), 100);
    middle.store(0, Ordering::SeqCst);
    last.store(0, Ordering::SeqCst);

    let cut = edit(&home, |tx| tx.put(a, VALUE, int(6)));
    println!("three-hop chain, middle cut off: {:?}", cut.derived());
    assert_eq!(middle.load(Ordering::SeqCst), 1, "B evaluates once");
    assert_eq!(last.load(Ordering::SeqCst), 0, "C ran past B's cutoff");
    assert_eq!((cut.derived().evaluated, cut.derived().cut_off), (1, 1));

    let through = edit(&home, |tx| tx.put(a, VALUE, int(-6)));
    println!("three-hop chain, change through: {:?}", through.derived());
    assert_eq!(
        (middle.load(Ordering::SeqCst), last.load(Ordering::SeqCst)),
        (2, 1)
    );
    assert_eq!(through.derived().evaluated, 2);
    assert_eq!(shown(&home, stage, STAGED), -100);
}

/// `RESULT = if FLAG { TARGET->VALUE } else { OTHER->VALUE }`.
fn switch(reads: &mut DerivedReads<'_, '_>, formula: EntityId) -> Result<i64, Unproduced> {
    let flag = int_of(reads.get(formula, FLAG)?) != 0;
    let pointer = if flag { TARGET } else { OTHER };
    match reads.follow(formula, pointer, 0)? {
        Some(cell) => Ok(int_of(reads.get(cell, VALUE)?)),
        None => Ok(0),
    }
}

#[test]
fn switching_branches_to_an_equal_value_cuts_off_and_moves_the_dependencies() {
    let calls = Calls::default();
    let home = home(sheet((&calls, switch), None), &RamDisk::new());
    let ((formula, x, y), _) = home
        .act(MAIN, |tx| {
            reader(tx)?;
            let (x, y) = (cell(tx, 1, 4)?, cell(tx, 2, 4)?);
            let formula = tx.create(FORMULA, 3, SCOPE)?;
            tx.put(formula, FLAG, int(1))?;
            tx.put(formula, TARGET, vec![Value::Entity(x)])?;
            tx.put(formula, OTHER, vec![Value::Entity(y)])?;
            Ok((formula, x, y))
        })
        .unwrap();
    calls.store(0, Ordering::SeqCst);

    let switched = edit(&home, |tx| tx.put(formula, FLAG, int(0)));
    println!("branch switch, X == Y: {:?}", switched.derived());
    assert_eq!(
        (switched.derived().evaluated, switched.derived().cut_off),
        (1, 1)
    );
    assert_eq!(shown(&home, formula, RESULT), 4);

    let old = edit(&home, |tx| tx.put(x, VALUE, int(40)));
    println!("branch switch, edit old X: {:?}", old.derived());
    assert_eq!(
        old.derived().evaluated,
        0,
        "X, no longer read, re-ran the formula"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let new = edit(&home, |tx| tx.put(y, VALUE, int(41)));
    println!("branch switch, edit Y: {:?}", new.derived());
    assert_eq!(new.derived().evaluated, 1);
    assert_eq!(shown(&home, formula, RESULT), 41);
}

/// `RESULT = sum of VALUE over the cluster TARGET->VALUE names`.
fn cluster_sum(reads: &mut DerivedReads<'_, '_>, formula: EntityId) -> Result<i64, Unproduced> {
    let cluster = int_of(reads.get(formula, FLAG)?) as u64;
    let mut sum = 0;
    reads.scan_cluster(cluster, VALUE, |_, fields| {
        if let Some(Value::Int(value)) = fields.first() {
            sum += value;
        }
    })?;
    Ok(sum)
}

/// A checkpointed home whose one formula sums a cluster of `rows` cells;
/// answers it reopened cold, the formula, one cell of the summed cluster
/// and one of an unrelated cluster.
fn summed_cluster(rows: i64, calls: &Calls) -> (Home, EntityId, EntityId, EntityId) {
    let disk = RamDisk::new();
    let (formula, inside, outside) = {
        let home = home(sheet((calls, cluster_sum), None), &disk);
        let (inside, _) = home
            .act(MAIN, |tx| {
                reader(tx)?;
                let first = cell(tx, 2, 1)?;
                for _ in 1..rows {
                    cell(tx, 2, 1)?;
                }
                Ok(first)
            })
            .unwrap();
        let ((formula, outside), _) = home
            .act(MAIN, |tx| {
                let outside = cell(tx, 3, 5)?;
                let formula = tx.create(FORMULA, 1, SCOPE)?;
                tx.put(formula, FLAG, int(2))?;
                Ok((formula, outside))
            })
            .unwrap();
        assert_eq!(shown(&home, formula, RESULT), rows);
        home.checkpoint().unwrap();
        (formula, inside, outside)
    };
    calls.store(0, Ordering::SeqCst);
    (
        home(sheet((calls, cluster_sum), None), &disk),
        formula,
        inside,
        outside,
    )
}

#[test]
fn a_cluster_scan_over_sixty_five_thousand_rows_ignores_other_clusters_after_a_cold_reopen() {
    const ROWS: i64 = 65_536;
    let small_calls = Calls::default();
    let (small, _, _, small_outside) = summed_cluster(1_024, &small_calls);
    let calls = Calls::default();
    let (home, formula, inside, outside) = summed_cluster(ROWS, &calls);

    let (unrelated, allocated) =
        allocations_during(|| edit(&home, |tx| tx.put(outside, VALUE, int(6))));
    let (_, small_allocated) =
        allocations_during(|| edit(&small, |tx| tx.put(small_outside, VALUE, int(6))));
    println!(
        "cluster scan: unrelated edit {:?}; allocations {} at 65,536 rows vs {} at 1,024",
        unrelated.derived(),
        allocated.count,
        small_allocated.count
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "a cold reopen or an unrelated edit ran the scan"
    );
    assert_eq!(unrelated.derived().evaluated, 0);
    assert_eq!(unrelated.derived().range_checks, 0);
    assert!(
        allocated.count <= small_allocated.count * 5 / 4 + 64,
        "an unrelated edit grew with the summed cluster: {} vs {}",
        allocated.count,
        small_allocated.count
    );

    let summed = edit(&home, |tx| tx.put(inside, VALUE, int(2)));
    println!("cluster scan: in-cluster edit {:?}", summed.derived());
    assert_eq!(
        (calls.load(Ordering::SeqCst), summed.derived().evaluated),
        (1, 1)
    );
    assert_eq!(shown(&home, formula, RESULT), ROWS + 1);
}

#[test]
fn rewriting_a_field_with_its_own_value_commits_no_change_and_runs_no_producer() {
    let calls = Calls::default();
    let home = home(sheet((&calls, chase), None), &RamDisk::new());
    let ((formula, b), _) = home
        .act(MAIN, |tx| {
            reader(tx)?;
            let b = cell(tx, 1, 7)?;
            let formula = tx.create(FORMULA, 2, SCOPE)?;
            tx.put(formula, TARGET, vec![Value::Entity(b)])?;
            Ok((formula, b))
        })
        .unwrap();
    calls.store(0, Ordering::SeqCst);
    let receipt = edit(&home, |tx| tx.put(b, VALUE, int(7)));
    assert!(!receipt.changed(), "a same-value write moved the head");
    assert_eq!(
        (calls.load(Ordering::SeqCst), receipt.derived().evaluated),
        (0, 0)
    );
    assert_eq!(shown(&home, formula, RESULT), 7);
}
