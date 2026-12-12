//! A rollup may sit in the cluster it rolls up: a cluster scan of one aspect
//! reads the outputs of that aspect alone, so a total kept beside the cells
//! it sums, and a grand total over those totals, settle in one pass, see
//! every output fresh, and stand as settled after a cold reopen.

use worth_authz::{FieldPolicy, RebacPolicy};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, Home, Schema, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::classes::Class;
use super::fixture::{clock, open, SCOPE};

const CELL: TableId = TableId::new(33);
const TOTALS: TableId = TableId::new(34);
const LABEL: SchemaAspectId = SchemaAspectId::new(4);
const VALUE: SchemaAspectId = SchemaAspectId::new(1);
/// Derived: the sum of `VALUE` over the cluster the total sits in.
const SUM: SchemaAspectId = SchemaAspectId::new(2);
/// Derived: the sum of `SUM` over the same cluster, its own row included.
const GRAND: SchemaAspectId = SchemaAspectId::new(3);
/// The cluster the cells and the total share; cluster 1 holds others.
const SHEET: u64 = 0;
/// Cells and totals are disclosed with the one owner of their cluster.
const SHEETS: TableId = TableId::new(37);
const CELLS: Class = Class {
    child: CELL,
    owner: SHEETS,
    via: 37,
};
const TOTALLED: Class = Class {
    child: TOTALS,
    owner: SHEETS,
    via: 38,
};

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
    let schema = Schema::builder()
        .table(CELL)
        .table(TOTALS)
        .table(SHEETS)
        .policy(TOTALLED.inherited(CELLS.inherited(RebacPolicy::new())));
    TOTALLED
        .declare(CELLS.declare(schema))
        .aspect(AspectDecl::fields(VALUE, CELL, &open_field))
        .aspect(AspectDecl::fields(LABEL, CELL, &open_field))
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

fn check_rollup_dependencies(home: &Home, total: EntityId, cells: &[EntityId]) {
    let who = super::fixture::principal(1);
    super::fixture::admit(home, who, SCOPE, &[worth_authz::Ability::Read]);
    let budget = worth_relational::CausalBudget {
        max_depth: 2,
        max_nodes: 51,
    };
    let view = home.view(MAIN, who, None).unwrap();
    let tree = view.why_derived(total, GRAND, budget).unwrap().unwrap();
    assert_eq!(tree.edges[0], ((total, GRAND), (total, SUM)));
    assert_eq!(tree.edges.len(), 51);
    assert!(cells
        .iter()
        .all(|cell| tree.edges.contains(&((total, SUM), (*cell, VALUE)))));
    assert!(!tree.truncated);
    let unrelated = view.impact(cells[0], LABEL, budget).unwrap();
    assert!(unrelated.derived.is_empty() && !unrelated.truncated);
    let impact = view.impact(cells[0], VALUE, budget).unwrap();
    assert_eq!(impact.derived, [(total, SUM), (total, GRAND)]);
    let direct = view
        .impact(
            cells[0],
            VALUE,
            worth_relational::CausalBudget {
                max_depth: 1,
                ..budget
            },
        )
        .unwrap();
    assert_eq!(direct.derived, [(total, SUM)]);
    assert!(direct.truncated);
}

#[test]
fn backup_refolds_the_cold_derived_range_footprint() {
    use worth_id::HomeId;
    use worth_relational::{inspect_checkpoint, Error};
    use worth_store::{
        BackupArchive, BackupRequest, DirectoryMode, RamMedia, RecoveryLimits, Store, StoreConfig,
    };

    let disk = RamDisk::new();
    let home = open(&disk, sheet(), &clock());
    home.act(MAIN, |tx| {
        let cell = CELLS.create(tx, SHEET, SCOPE)?;
        tx.put(cell, VALUE, int(7))?;
        TOTALLED.create(tx, SHEET, SCOPE)
    })
    .unwrap();
    let inspect = |home: Home| {
        let limits = RecoveryLimits::default();
        let request = BackupRequest {
            attempt: [1; 32],
            deployment: [2; 32],
            limits,
        };
        let mut archive = BackupArchive::on_media(
            std::sync::Arc::new(RamMedia::new(&RamDisk::new())),
            DirectoryMode::CreateOnly,
        )
        .unwrap();
        let receipt = home.backup(&mut archive, request, [3; 32]).unwrap();
        drop(home);
        let base = archive.verify(receipt.id, limits).unwrap();
        inspect_checkpoint(
            &base,
            receipt.cut.home,
            request.deployment,
            [3; 32],
            &sheet(),
            limits,
        )
    };
    inspect(home).unwrap();
    {
        let config = StoreConfig::new(HomeId::from_bytes([9; 16]));
        let (store, recovery) = Store::open(RamMedia::new(&disk), config).unwrap();
        let root = recovery.roots()[0];
        let pages = store.pages();
        let mut manifest = pages.read(root).unwrap().to_vec();
        assert_eq!(manifest[0], 0);
        let footprint = manifest.last_chunk_mut::<41>().unwrap();
        let ranges = &mut footprint[16..32];
        assert_ne!(ranges, &[0; 16]);
        ranges.fill(0);
        let forged = pages
            .write(&manifest, &pages.children(root).unwrap())
            .unwrap();
        store.checkpoint(&[forged], store.last_lsn()).unwrap();
    }
    assert_eq!(
        inspect(open(&disk, sheet(), &clock())),
        Err(Error::Corrupt("checkpoint subtree measure"))
    );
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
                let cell = CELLS.create(tx, SHEET, SCOPE)?;
                tx.put(cell, VALUE, int(value))?;
                cells.push(cell);
            }
            tx.put(cells[0], LABEL, int(1))?;
            let elsewhere = CELLS.create(tx, 1, SCOPE)?;
            tx.put(elsewhere, VALUE, int(7))?;
            Ok((TOTALLED.create(tx, SHEET, SCOPE)?, cells, elsewhere))
        })
        .expect("the sheet commits");
    assert_eq!(created.derived().phases, 1, "{:?}", created.derived());
    assert_eq!(
        (shown(&home, total, SUM), shown(&home, total, GRAND)),
        (1275, 1275)
    );

    check_rollup_dependencies(&home, total, &cells);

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

/// A later edit that moves only a total does not stand between a merge
/// and its undo: undo compares the fields the merge wrote, and the total
/// is recomputed from what the revert leaves.
#[test]
fn a_total_moved_after_the_merge_does_not_block_its_undo() {
    use worth_authz::{Ability, BranchProtection, Grant, GrantTarget, Rights};
    use worth_relational::{
        no_note, DurabilityPolicy, ForkPlan, ForkProtection, MergeOptions, Reader, Resolutions,
    };

    let home = open(&RamDisk::new(), sheet(), &clock());
    let actor = super::fixture::principal(3);
    super::fixture::admit(
        &home,
        actor,
        SCOPE,
        &[Ability::Read, Ability::Write, Ability::Merge],
    );
    let ((total, merged_cell, later_cell), _) = home
        .act(MAIN, |tx| {
            tx.grant(&Grant::allow(
                super::fixture::principal(7),
                actor,
                Rights::of(&[Ability::Read, Ability::Fork, Ability::Merge]),
                GrantTarget::Branch(MAIN),
            ))?;
            let merged_cell = CELLS.create(tx, SHEET, SCOPE)?;
            let later_cell = CELLS.create(tx, SHEET, SCOPE)?;
            tx.put(merged_cell, VALUE, int(1))?;
            tx.put(later_cell, VALUE, int(2))?;
            Ok((TOTALLED.create(tx, SHEET, SCOPE)?, merged_cell, later_cell))
        })
        .unwrap();
    let durable = DurabilityPolicy::PowerLossDurable;
    let source = home.fork(MAIN, durable, no_note).unwrap();
    home.act(source, |tx| tx.put(merged_cell, VALUE, int(10)))
        .unwrap();
    home.act(MAIN, |tx| tx.put(later_cell, LABEL, int(1)))
        .unwrap();
    let options = MergeOptions::default();
    let receipt = home.merge_branch(MAIN, source, &options, None).unwrap();
    let merged = receipt.commit().unwrap();
    assert_eq!(shown(&home, total, SUM), 12);
    home.act(MAIN, |tx| tx.put(later_cell, VALUE, int(20)))
        .unwrap();
    assert_eq!(shown(&home, total, SUM), 30);

    let reader = Reader::new(actor);
    let fork = ForkPlan {
        by: Some(actor),
        protection: ForkProtection::UndoMerge(BranchProtection::open(), reader, merged),
        ..durable.into()
    };
    let proposal = home.fork(MAIN, fork, no_note).unwrap();
    home.prepare_revert(proposal, MAIN, merged, reader, |_| {
        Ok::<_, worth_relational::Error>(())
    })
    .unwrap();
    let review = home
        .preview_merge(MAIN, proposal, &Resolutions::new())
        .unwrap();
    home.undo_merge(
        (MAIN, proposal),
        merged,
        reader,
        &Resolutions::new(),
        review.digest,
    )
    .unwrap();
    assert_eq!(shown(&home, total, SUM), 21);
    assert_eq!(shown(&home, total, GRAND), 21);
}
