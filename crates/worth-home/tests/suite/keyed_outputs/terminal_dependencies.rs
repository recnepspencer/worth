//! Exercise both durable paths with producers whose registration order
//! differs from their dependencies.
use super::*;
use worth_relational::{DeclarationBinding, LoggedDelta, RootDelta};
use worth_store::{Store, StoreConfig};

const OTHER: TableId = TableId::new(34);
const NOTE: TableId = TableId::new(35);
const THIRD: SchemaAspectId = SchemaAspectId::new(9);

fn first() -> DerivedDecl {
    writer(OUTPUT, LINE)
}

fn second() -> DerivedDecl {
    DerivedDecl::tracked(SECOND, |reads, id| {
        let value = reads.produced(id, OUTPUT)?.unwrap().to_vec();
        Ok(DerivedOutput::Inline(value))
    })
    .emits(RECEIPT)
}

fn unrelated() -> SchemaBuilder {
    builder()
        .table(OTHER)
        .table(NOTE)
        .aspect(AspectDecl::field(THIRD, OTHER, FieldPolicy::Open))
        .derived(
            DerivedDecl::tracked(THIRD, |_, _| {
                Ok(DerivedOutput::Inline(vec![Value::UInt(7)]))
            })
            .emits(NOTE)
            .terminal_rows(&[], &[]),
        )
}

fn binding(schema: Schema) -> DeclarationBinding {
    let disk = RamDisk::new();
    let home = open(&disk, schema, &clock());
    let config = StoreConfig::new(home.home_id());
    drop(home);
    let (_store, recovery) = Store::open(RamMedia::new(&disk), config).unwrap();
    let logged = LoggedDelta::from_record(recovery.records()[0].payload()).unwrap();
    let RootDelta::Incarnation { declarations, .. } = logged.delta else {
        panic!("expected the opening incarnation")
    };
    declarations
}

#[test]
fn table_reads_and_explicit_edges_have_one_order_and_one_persisted_binding() {
    let by_table = builder()
        .derived(first().terminal_rows(&[], &[]))
        .derived(second().terminal_rows(&[LINE], &[]))
        .build()
        .unwrap();
    let explicit = builder()
        .derived(second().terminal_rows(&[], &[OUTPUT]))
        .derived(first().terminal_rows(&[], &[]))
        .build()
        .unwrap();
    let extended = unrelated()
        .derived(second().terminal_rows(&[LINE], &[OUTPUT]))
        .derived(first().terminal_rows(&[], &[]))
        .build()
        .unwrap();
    for schema in [&by_table, &explicit, &extended] {
        let levels = schema
            .derived()
            .iter()
            .map(|d| (d.output(), d.terminal_stage()))
            .collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(levels[&OUTPUT], Some(0));
        assert_eq!(levels[&SECOND], Some(1));
    }
    let stored = binding(by_table);
    assert_eq!(stored, binding(explicit));
    let added = binding(extended);
    assert_eq!(added.terminals.len(), 3);
    assert_eq!(stored.terminals[&SECOND.get()].1, [OUTPUT.get()].into());
    for (output, edge) in stored.terminals {
        assert_eq!(added.terminals[&output], edge);
    }
}

#[test]
fn an_independent_terminal_domain_can_reopen_and_update_retained_targets() {
    for checkpoint in [false, true] {
        let disk = RamDisk::new();
        let clock = clock();
        let chain = |b: SchemaBuilder| {
            b.derived(first().terminal_rows(&[], &[]))
                .derived(second().terminal_rows(&[], &[OUTPUT]))
                .build()
                .unwrap()
        };
        let home = open(&disk, chain(builder()), &clock);
        let order = home.act(MAIN, |tx| tx.create(ORDER, 4, SCOPE)).unwrap().0;
        if checkpoint {
            home.checkpoint().unwrap();
        }
        drop(home);
        let home = open(&disk, chain(unrelated()), &clock);
        let other = home
            .act(MAIN, |tx| {
                assert_eq!(tx.get(order, SECOND)?, Some(vec![Value::UInt(1)]));
                tx.delete(order)?;
                tx.create(OTHER, 5, SCOPE)
            })
            .unwrap()
            .0;
        home.checkpoint().unwrap();
        drop(home);
        let home = open(&disk, chain(unrelated()), &clock);
        let mut tx = home.begin(MAIN, None).unwrap();
        assert_eq!(tx.get(other, THIRD).unwrap(), Some(vec![Value::UInt(7)]));
        assert!(!tx.exists(order).unwrap());
    }
}

#[test]
fn reversing_a_terminal_edge_refuses_wal_and_checkpoint_recovery() {
    for checkpoint in [false, true] {
        let disk = RamDisk::new();
        let clock = clock();
        let original = builder()
            .derived(first().terminal_rows(&[], &[]))
            .derived(second().terminal_rows(&[], &[OUTPUT]))
            .build()
            .unwrap();
        let home = open(&disk, original.clone(), &clock);
        home.act(MAIN, |tx| tx.create(ORDER, 4, SCOPE)).unwrap();
        if checkpoint {
            home.checkpoint().unwrap();
        }
        drop(home);
        let reversed = builder()
            .derived(first().terminal_rows(&[], &[SECOND]))
            .derived(second().terminal_rows(&[], &[]))
            .build()
            .unwrap();
        assert!(matches!(
            Home::open(RamMedia::new(&disk), reversed, config(&clock)),
            Err(Error::Schema("incompatible index or derived declarations"))
        ));
        drop(open(&disk, original, &clock));
    }
}

#[test]
fn changing_predecessors_without_changing_levels_still_refuses_reopen() {
    let schema = |after: &[SchemaAspectId]| {
        unrelated()
            .derived(first().terminal_rows(&[], &[]))
            .derived(second().terminal_rows(&[], after))
            .build()
            .unwrap()
    };
    let disk = RamDisk::new();
    let clock = clock();
    let home = open(&disk, schema(&[OUTPUT]), &clock);
    home.checkpoint().unwrap();
    drop(home);
    let changed = schema(&[OUTPUT, THIRD]);
    assert_eq!(changed.derived().last().unwrap().terminal_stage(), Some(1));
    assert!(matches!(
        Home::open(RamMedia::new(&disk), changed, config(&clock)),
        Err(Error::Schema("incompatible index or derived declarations"))
    ));
}

#[test]
fn adding_a_writer_cannot_leave_retained_subjects_without_outputs() {
    let disk = RamDisk::new();
    let clock = clock();
    let home = open(&disk, builder().build().unwrap(), &clock);
    home.act(MAIN, |tx| tx.create(ORDER, 4, SCOPE)).unwrap();
    drop(home);
    let added = builder()
        .derived(first().terminal_rows(&[], &[]))
        .build()
        .unwrap();
    assert!(matches!(
        Home::open(RamMedia::new(&disk), added, config(&clock)),
        Err(Error::Schema("incompatible index or derived declarations"))
    ));
}

#[test]
fn terminal_feedback_through_reads_or_explicit_predecessors_refuses_assembly() {
    for (left, right) in [
        (
            first().terminal_rows(&[RECEIPT], &[]),
            second().terminal_rows(&[LINE], &[]),
        ),
        (
            first().terminal_rows(&[], &[SECOND]),
            second().terminal_rows(&[], &[OUTPUT]),
        ),
        (
            first().terminal_rows(&[], &[OUTPUT]),
            second().terminal_rows(&[], &[]),
        ),
    ] {
        assert!(matches!(
            builder().derived(left).derived(right).build(),
            Err(Error::ProducerStageCycle)
        ));
    }
}

#[test]
fn a_live_archive_restores_across_an_independent_terminal_extension() {
    use std::sync::Arc;
    use worth_home::{inspect_prefix, HomeConfig, LaterAuthority, Restored};
    use worth_id::HomeId;
    use worth_store::{
        ArchivePlan, BackupArchive, BackupRequest, DirectoryMode, RecoveryLimits, StoreSource,
    };

    let limits = RecoveryLimits::default();
    let deployment = [2; 32];
    let release = [3; 32];
    let disk = RamDisk::new();
    let schema = |b: SchemaBuilder| b.derived(first().terminal_rows(&[], &[])).build().unwrap();
    let home = open(&disk, schema(builder()), &clock());
    let order = home.act(MAIN, |tx| tx.create(ORDER, 4, SCOPE)).unwrap().0;
    let mut archive = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    let plan = ArchivePlan {
        archive_id: [4; 32],
        hold_bytes_cap: 1 << 20,
        max_frames_per_range: 16,
        request: BackupRequest {
            attempt: [5; 32],
            deployment,
            limits,
        },
    };
    let base = home.start_archive(&mut archive, plan, release).unwrap();
    Store::activate_archive(home.archive_control(), &base).unwrap();
    drop(home);

    let extended = schema(unrelated());
    let home = open(&disk, extended.clone(), &clock());
    let other = home.act(MAIN, |tx| tx.create(OTHER, 5, SCOPE)).unwrap().0;
    let tip = home
        .archive_step(&mut archive, 16)
        .unwrap()
        .acknowledged
        .unwrap();
    let chain = archive.verify_chain(tip, limits).unwrap();
    let point = chain.point(tip.through()).unwrap();
    let inspect = |installed: &Schema| {
        inspect_prefix(
            &chain,
            point,
            base.cut.home,
            (deployment, release),
            installed,
            limits,
        )
    };
    // The base alone matches the old schema. Its later incarnation must still bind.
    assert!(matches!(
        inspect(&schema(builder())),
        Err(Error::Schema("incompatible index or derived declarations"))
    ));
    let report = inspect(&extended).unwrap();
    assert_eq!(report.main_head, home.branch(MAIN).unwrap().head());
    let Restored::Child(child, _) = Home::restore(
        StoreSource::Shared(Arc::new(RamMedia::new(&RamDisk::new()))),
        extended,
        HomeConfig::new(HomeId::from_bytes([53; 16]), clock()),
        (base.cut.home, deployment, release),
        (&chain, point, limits),
        LaterAuthority::Refuse,
    )
    .unwrap() else {
        panic!("the archive tip has no later revocations");
    };
    let mut tx = child.begin(MAIN, None).unwrap();
    assert_eq!(tx.get(order, OUTPUT).unwrap(), Some(vec![Value::UInt(1)]));
    assert_eq!(tx.get(other, THIRD).unwrap(), Some(vec![Value::UInt(7)]));
}
