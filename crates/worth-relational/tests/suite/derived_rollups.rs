//! A rollup may sit in the cluster it rolls up: a cluster scan of one aspect
//! reads the outputs of that aspect alone, so a total kept beside the cells
//! it sums, and a grand total over those totals, settle in one pass, see
//! every output fresh, and stand as settled after a cold reopen.

use worth_authz::FieldPolicy;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, Home, Schema, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::fixture::{clock, open, SCOPE};

const CELL: TableId = TableId::new(33);
const TOTALS: TableId = TableId::new(34);
const VALUE: SchemaAspectId = SchemaAspectId::new(1);
/// Derived: the sum of `VALUE` over the cluster the total sits in.
const SUM: SchemaAspectId = SchemaAspectId::new(2);
/// Derived: the sum of `SUM` over the same cluster, its own row included.
const GRAND: SchemaAspectId = SchemaAspectId::new(3);
/// The cluster the cells and the total share; cluster 1 holds others.
const SHEET: u64 = 0;

fn int(value: i64) -> Vec<Value> {
    vec![Value::Int(value)]
}

fn int_of(fields: &[Value]) -> i64 {
    match fields.first() {
        Some(Value::Int(value)) => *value,
        _ => 0,
    }
}

fn sheet() -> Schema {
    let open_field = [FieldPolicy::Open];
    let sum_of = |aspect| {
        move |reads: &mut worth_relational::DerivedReads<'_, '_>, _: EntityId| {
            let mut total = 0;
            reads.scan_cluster(SHEET, aspect, |_, fields| total += int_of(fields))?;
            Ok(DerivedOutput::Inline(int(total)))
        }
    };
    Schema::builder()
        .table(CELL)
        .table(TOTALS)
        .aspect(AspectDecl::fields(VALUE, CELL, &open_field))
        .aspect(AspectDecl::fields(SUM, TOTALS, &open_field))
        .aspect(AspectDecl::fields(GRAND, TOTALS, &open_field))
        .derived(DerivedDecl::tracked(SUM, sum_of(VALUE)))
        .derived(DerivedDecl::tracked(GRAND, sum_of(SUM)))
        .build()
        .expect("the sheet schema is valid")
}

fn shown(home: &Home, total: EntityId, aspect: SchemaAspectId) -> i64 {
    home.act(MAIN, |tx| tx.get(total, aspect))
        .expect("reads")
        .0
        .map_or(0, |fields| int_of(&fields))
}

#[test]
fn totals_inside_the_cluster_they_sum_settle_in_one_pass_and_hydrate_cold() {
    let disk = RamDisk::new();
    let clock = clock();
    let home = open(&disk, sheet(), &clock);
    let ((total, cells, elsewhere), created) = home
        .act(MAIN, |tx| {
            let mut cells = Vec::new();
            for value in 1..=50 {
                let cell = tx.create(CELL, SHEET, SCOPE)?;
                tx.put(cell, VALUE, int(value))?;
                cells.push(cell);
            }
            let elsewhere = tx.create(CELL, 1, SCOPE)?;
            tx.put(elsewhere, VALUE, int(7))?;
            Ok((tx.create(TOTALS, SHEET, SCOPE)?, cells, elsewhere))
        })
        .expect("the sheet commits");
    assert_eq!(created.derived().phases, 1, "{:?}", created.derived());
    assert_eq!(
        (shown(&home, total, SUM), shown(&home, total, GRAND)),
        (1275, 1275)
    );

    let (_, edited) = home
        .act(MAIN, |tx| tx.put(cells[9], VALUE, int(110)))
        .expect("an edit commits");
    let report = edited.derived();
    assert_eq!((report.evaluated, report.phases), (2, 1), "{report:?}");
    assert_eq!(shown(&home, total, GRAND), 1375);
    let (_, unrelated) = home
        .act(MAIN, |tx| tx.put(elsewhere, VALUE, int(8)))
        .expect("an edit elsewhere commits");
    assert_eq!(
        unrelated.derived().evaluated,
        0,
        "{:?}",
        unrelated.derived()
    );
    home.checkpoint().expect("checkpoint");
    drop(home);

    let home = open(&disk, sheet(), &clock);
    let (_, unrelated) = home
        .act(MAIN, |tx| tx.put(elsewhere, VALUE, int(9)))
        .expect("an edit elsewhere commits after the reopen");
    assert_eq!(
        unrelated.derived().evaluated,
        0,
        "{:?}",
        unrelated.derived()
    );
    let (_, edited) = home
        .act(MAIN, |tx| tx.put(cells[0], VALUE, int(101)))
        .expect("an edit commits after the reopen");
    assert_eq!(edited.derived().evaluated, 2, "{:?}", edited.derived());
    assert_eq!(shown(&home, total, GRAND), 1475);
}
