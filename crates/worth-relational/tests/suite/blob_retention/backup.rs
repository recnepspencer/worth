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
fn speculative_fork_refuses_before_reserving_archive_names() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let branch = home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, no_note)
        .unwrap();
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
    assert!(matches!(close,Err(Error::HoldersRemain(census)) if census.pinned_snapshots == 1));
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
