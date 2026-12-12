use super::*;
use worth_relational::inspect_checkpoint;
use worth_store::{
    BackupArchive, BackupParts, BackupRequest, DirectoryMode, PageRef, PagedNodeStore, RamMedia,
    RecoveryLimits, Store, StoreConfig,
};

fn request(attempt: u8) -> BackupRequest {
    BackupRequest {
        attempt: [attempt; 32],
        deployment: [2; 32],
        limits: RecoveryLimits::default(),
    }
}

#[test]
fn backup_before_the_first_edit_captures_the_new_durable_incarnation() {
    let disk = RamDisk::new();
    open(&disk, schema(), &clock()).close(no_record).unwrap();
    let (home, report) = Home::open(RamMedia::new(&disk), schema(), config(&clock())).unwrap();
    assert!(!report.writer_active);
    let through = home.store().durable_lsn();
    let mut archive = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    let receipt = home.backup(&mut archive, request(1), [3; 32]).unwrap();
    assert_eq!(receipt.cut.incarnation, report.incarnation + 1);
    assert_eq!(receipt.cut.epoch, report.epoch + 1);
    assert_eq!(receipt.cut.through, through + 1);
    let limits = request(1).limits;
    let base = archive.verify(receipt.id, limits).unwrap();
    inspect_checkpoint(&base, receipt.cut.home, [2; 32], [3; 32], &schema(), limits).unwrap();
}

#[test]
fn inspection_requires_tagged_content_but_not_collected_history() {
    fn copy(pages: &PagedNodeStore, page: PageRef, parts: &mut BackupParts<'_>) -> [u8; 32] {
        let links = pages
            .children(page)
            .unwrap()
            .into_iter()
            .map(|child| copy(pages, child, parts))
            .collect::<Vec<_>>();
        parts.page(&pages.read(page).unwrap(), &links).unwrap()
    }
    let home = open(&RamDisk::new(), schema(), &clock());
    let main = home.branch(MAIN).unwrap().head();
    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    let id = home.store().blobs().put(b"a").unwrap();
    let (_, target) = insert_blob(&home, branch, id);
    home.delete_branch::<Error>(branch, None, |_| Ok(()))
        .unwrap();
    let tag = principal(7);
    home.tag_frontier_expected(tag, None, target).unwrap();
    let mut archive = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    let receipt = home.backup(&mut archive, request(1), [3; 32]).unwrap();
    let limits = request(1).limits;
    let base = archive.verify(receipt.id, limits).unwrap();
    let inspect =
        |base| inspect_checkpoint(base, receipt.cut.home, [2; 32], [3; 32], &schema(), limits);
    assert_eq!(inspect(&base).unwrap().blobs, 1);
    let (scratch, _) = Store::open(
        RamMedia::new(&RamDisk::new()),
        StoreConfig::new(receipt.cut.home),
    )
    .unwrap();
    let page = base.rehydrate(scratch.pages(), limits).unwrap();
    let mut parts = archive.begin(request(2)).unwrap();
    let top = copy(scratch.pages(), page, &mut parts);
    let incomplete = parts.finish(receipt.cut, top).unwrap();
    let missing = archive.verify(incomplete.id, limits).unwrap();
    assert!(matches!(
        inspect(&missing),
        Err(Error::Corrupt("checkpoint retained blobs"))
    ));
    home.tag_frontier_expected(tag, Some(target), main).unwrap();
    assert_eq!(sweep(&home), 1);
    let later = home.backup(&mut archive, request(3), [3; 32]).unwrap();
    let historical = archive.verify(later.id, limits).unwrap();
    let report = inspect(&historical).unwrap();
    assert_eq!(report.blobs, 0);
    assert_eq!(report.commits, inspect(&base).unwrap().commits);
}

#[test]
fn with_checkpoint_inventory_accepts_a_memory_fork_but_backup_refuses_before_reserving_names() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let id = home.store().blobs().put(b"a").unwrap();
    let (_, main) = insert_blob(&home, MAIN, id);
    let branch = home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, no_note)
        .unwrap();
    let inventory = home
        .with_checkpoint_inventory(|_, pin, blobs, commits| {
            pin.read(pin.root())?;
            assert!(commits.contains(&main));
            Ok(blobs.clone())
        })
        .unwrap();
    assert_eq!(inventory, BTreeSet::from([id]));
    let mut archive = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    assert!(matches!(
        home.backup(&mut archive, request(1), [3; 32]),
        Err(Error::SpeculativeBranches)
    ));
    home.delete_branch::<Error>(branch, None, |_| Ok(()))
        .unwrap();
    home.backup(&mut archive, request(1), [3; 32]).unwrap();
}

#[test]
fn offline_inspection_accepts_effect_projections_without_dispatching_pending_work() {
    use super::super::{effect_ledger, fixture};
    use worth_relational::{DriverOutcome, EffectPosture};

    let home = fixture::home();
    effect_ledger::enqueue(&home, 1);
    let driver = effect_ledger::provider(DriverOutcome::Accepted);
    assert_eq!(home.drive_effects(&driver, 1).unwrap().dispatched, 1);
    effect_ledger::enqueue(&home, 2);
    home.set_effect_posture(EffectPosture::Inert).unwrap();
    let mut archive = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    let receipt = home.backup(&mut archive, request(1), [3; 32]).unwrap();
    drop(home);
    let limits = request(1).limits;
    let base = archive.verify(receipt.id, limits).unwrap();
    let report = inspect_checkpoint(
        &base,
        receipt.cut.home,
        [2; 32],
        [3; 32],
        &fixture::schema(),
        limits,
    )
    .unwrap();
    assert_eq!(report.cut, receipt.cut);
    assert_eq!(driver.sent.lock().unwrap().len(), 1);
}

#[test]
fn retired_tag_survives_copy_and_close_waits_for_archive_drain() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let main = home.branch(MAIN).unwrap().head();
    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    let id = home.store().blobs().put(b"a").unwrap();
    let (_, target) = insert_blob(&home, branch, id);
    home.delete_branch::<Error>(branch, None, |_| Ok(()))
        .unwrap();
    let tag = principal(7);
    let cut = home.tag_frontier_expected(tag, None, target).unwrap();
    let gate = Arc::new(Gate::default());
    let sink = GatedMedia::new(&RamDisk::new(), Gated::ArchiveSync, &gate);
    let mut archive = BackupArchive::on_media(sink, DirectoryMode::CreateOnly).unwrap();
    gate.arm();
    let copy = {
        let source = home.clone();
        spawn(move || {
            let result = source.backup(&mut archive, request(1), [3; 32]);
            (archive, result)
        })
    };
    gate.await_parked();
    let progress = {
        let source = home.clone();
        spawn(move || {
            source
                .tag_frontier_expected(tag, Some(target), main)
                .unwrap();
            source.checkpoint().unwrap();
            let removed = sweep(&source);
            let close = source.close(no_record);
            (removed, close)
        })
    };
    let (removed, close) = progress.finish("checkpoint and GC while archive is blocked");
    gate.release();
    let (mut archive, result) = copy.finish("archive completion");
    assert_eq!(removed, 0);
    assert!(matches!(close, Err(Error::HoldersRemain(census)) if census.pinned_snapshots == 1));
    assert_eq!(home.census().unwrap().pinned_snapshots, 0);
    assert!(matches!(
        home.backup(&mut archive, request(2), [3; 32]),
        Err(Error::HomeClosed)
    ));
    home.close(no_record).unwrap();
    let receipt = result.unwrap();
    assert_eq!(receipt.cut.through, cut.lsn());
    assert_eq!(receipt.cut.main, main);
    let limits = request(1).limits;
    let base = archive.verify(receipt.id, limits).unwrap();
    assert_eq!(base.blobs(), &BTreeMap::from([(id, 1)]));
    let report =
        inspect_checkpoint(&base, receipt.cut.home, [2; 32], [3; 32], &schema(), limits).unwrap();
    assert_eq!(report.tags, 1);
}

#[test]
fn ticket_only_content_is_excluded_without_losing_attached_duplicates() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let who = principal(6);
    admit(&home, who, SCOPE, &[Ability::Read, Ability::Write]);
    let upload = |bytes: &[u8]| {
        let mut upload = home.begin_upload(who).unwrap();
        upload.push(bytes).unwrap();
        upload.commit().unwrap()
    };
    let ticket = upload(b"a");
    let mut tx = home.begin(MAIN, Some(who)).unwrap();
    let node = tx.create(NODE, 0, SCOPE).unwrap();
    tx.bind_blob(node, LABEL, ticket).unwrap();
    home.commit(tx).into_result().unwrap();
    upload(b"a");
    upload(b"ticket only");
    drop(home.begin_upload(who).unwrap());
    let mut archive = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    let receipt = home.backup(&mut archive, request(1), [3; 32]).unwrap();
    let limits = request(1).limits;
    let base = archive.verify(receipt.id, limits).unwrap();
    let report =
        inspect_checkpoint(&base, receipt.cut.home, [2; 32], [3; 32], &schema(), limits).unwrap();
    assert_eq!(report.blobs, 1);
    assert_eq!(report.excluded_uploads, 1);
    assert_eq!(report.excluded_finished, 2);
    assert_eq!(report.attached_tickets, 1);
}
