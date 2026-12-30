use super::*;
use worth_store::Store;

const OTHER: TableId = TableId::new(34);
const NOTE: TableId = TableId::new(35);
const THIRD: SchemaAspectId = SchemaAspectId::new(9);

fn unrelated() -> SchemaBuilder {
    builder()
        .table(OTHER)
        .table(NOTE)
        .aspect(AspectDecl::field(THIRD, OTHER, FieldPolicy::Open))
        .derived(
            DerivedDecl::tracked(THIRD, |_, _| {
                Ok(DerivedOutput::Inline(vec![Value::UInt(7)]))
            })
            .emits(NOTE),
        )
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
    let schema = |b: SchemaBuilder| b.derived(writer(OUTPUT, LINE)).build().unwrap();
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

#[test]
fn an_extension_cannot_take_an_empty_table_or_relation_or_move_a_retained_slot() {
    let disk = RamDisk::new();
    let retained = SchemaAspectId::new(5);
    let base = || {
        builder()
            .aspect(AspectDecl::field(retained, ORDER, FieldPolicy::Open))
            .relation(RelationDecl::new(1, ORDER, RECEIPT))
            .derived(writer(retained, LINE))
    };
    let home = open(&disk, base().build().unwrap(), &clock());
    home.checkpoint().unwrap();
    drop(home);

    let fresh = |id| DerivedDecl::tracked(id, |_, _| Ok(DerivedOutput::Absent));
    for added in [
        fresh(THIRD).emits(RECEIPT),
        fresh(THIRD).emits_link(1),
        fresh(THIRD),
        fresh(SchemaAspectId::new(4)).emits(NOTE),
    ] {
        let installed = base()
            .table(OTHER)
            .table(NOTE)
            .aspect(AspectDecl::field(added.output(), OTHER, FieldPolicy::Open))
            .derived(added)
            .build()
            .unwrap();
        assert!(matches!(
            Home::open(RamMedia::new(&disk), installed, config(&clock())),
            Err(Error::Schema("incompatible index or derived declarations"))
        ));
    }
}

#[test]
fn a_verified_archive_still_has_to_name_its_own_manifest_layout() {
    use std::sync::Arc;
    use worth_store::{BackupArchive, BackupRequest, DirectoryMode, RecoveryLimits, StoreConfig};

    let disk = RamDisk::new();
    let schema = builder().build().unwrap();
    let home = open(&disk, schema.clone(), &clock());
    let mut archive = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    let request = BackupRequest {
        attempt: [1; 32],
        deployment: [2; 32],
        limits: RecoveryLimits::default(),
    };
    let mut cut = home.backup(&mut archive, request, [3; 32]).unwrap().cut;
    drop(home);
    // Store authenticates the cut supplied by its caller. Give it a real
    // checkpoint with a mismatched declaration digest and valid checksums.
    let (store, recovery) = Store::open(RamMedia::new(&disk), StoreConfig::new(cut.home)).unwrap();
    let mut parts = archive
        .begin(BackupRequest {
            attempt: [4; 32],
            ..request
        })
        .unwrap();
    let top = worth_relational::transplant(
        store.pages(),
        recovery.roots()[0],
        &mut Default::default(),
        |body, links| Ok(parts.page(body, links)?),
    )
    .unwrap();
    cut.epoch = store.epoch().get();
    cut.declarations[0] ^= 1;
    let receipt = parts
        .finish(&store.covered_range(u64::MAX).unwrap(), cut, top)
        .unwrap();
    let base = archive.verify(receipt.id, request.limits).unwrap();
    assert_eq!(
        worth_home::inspect_checkpoint(
            &base,
            cut.home,
            request.deployment,
            cut.release,
            &schema,
            request.limits
        ),
        Err(Error::Corrupt("checkpoint cut mismatch"))
    );
}
