//! S24: a sealed review travels as an archive. It exports the same bytes each
//! time, imports onto another Home that retains the history it stands on, and
//! is approved there as the review that was sealed.
use worth_query_host::facade::audit::BranchAuditOperation;
use worth_query_host::facade::branches::{
    MergeDenial, MergeProposal, ReviewArchive, ReviewArchiveDigest,
};

use super::archive_transport::SavedDirectory;
use super::reviewing::{approve, digest, propose, proposed, retitle};
use super::*;

#[test]
fn a_live_review_exports_the_same_bytes_twice_and_records_each_export() {
    on_each_medium("archive-export", |room| {
        let main = room.main();
        room.edit(main, "bolt", retitle("shared bolt"));
        let side = room.cut(main, "offline");
        room.edit(side, "bolt", retitle("offline bolt"));
        let proposal = proposed(propose(&room, main, side, "archive"));
        let session = room.session();
        let branches = session.branches();
        let archive = branches.export_review_archive(proposal.id()).unwrap();
        assert_eq!(
            branches.export_review_archive(proposal.id()).unwrap(),
            archive
        );
        assert!(archive.bytes().starts_with(b"WQREVW01"));
        let exports = audited(&room, BranchAuditOperation::ExportReviewArchive);
        assert_eq!(exports.len(), 2);
    });
}

/// The audit records of `operation`, as (principal, refusal) pairs.
pub(super) fn audited(
    room: &Stockroom,
    operation: BranchAuditOperation,
) -> Vec<(String, Option<String>)> {
    let audit = room.session().branches().audit_log(None, 256).unwrap();
    audit
        .iter()
        .filter(|entry| entry.operation() == Some(operation))
        .map(|entry| {
            let refusal = entry.refusal_code().map(str::to_owned);
            (entry.principal().1.to_owned(), refusal)
        })
        .collect()
}

/// A Directory Home that will be restored, as another Home, to what it holds
/// when this is made.
pub(super) struct SharedOrigin(SavedDirectory);

impl SharedOrigin {
    pub(super) fn save(room: Stockroom) -> (Self, PathBuf) {
        let path = room.path.clone().expect("a Directory Home");
        room.home
            .close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .expect("the Home closes");
        (Self(SavedDirectory::save(&path)), path)
    }

    pub(super) fn restore(&self, source: Stockroom) -> Stockroom {
        source
            .home
            .close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .expect("the source Home closes");
        Stockroom::open(Some(self.0.restore()), 0)
    }
}

/// Main retitles the bolt; `offline` counts a delivery and adds a label.
pub(super) fn offline_review(room: &Stockroom) -> (ReviewArchive, MergeProposal<StockSchema>) {
    let main = room.main();
    let side = room.cut(main, "offline");
    room.edit(side, "bolt", Edit::Receive(5));
    room.edit(side, "bolt", Edit::Label("cold".to_owned()));
    let proposal = proposed(propose(room, main, side, "offline"));
    let archive = room
        .session()
        .branches()
        .export_review_archive(proposal.id());
    (archive.expect("the review exports"), proposal)
}

pub(super) fn import(
    room: &Stockroom,
    bytes: &[u8],
    digest: ReviewArchiveDigest,
) -> Result<MergeProposal<StockSchema>, BranchDenial> {
    room.session()
        .branches()
        .import_review_archive(bytes, digest)
}

/// Import, review and approve; answers the review digest it was approved under.
pub(super) fn approve_imported(
    room: &Stockroom,
    archive: &ReviewArchive,
) -> worth_query_host::facade::branches::ReviewDigest {
    let at = super::reviewing::head(room, room.main());
    let imported = import(room, archive.bytes(), archive.digest()).expect("imported");
    let again = import(room, archive.bytes(), archive.digest()).expect("imported again");
    assert_eq!(
        again.id(),
        imported.id(),
        "an import answers its review again"
    );
    let reviewed = digest(room, &imported);
    let landed = approve(room, &imported, reviewed, at, "imported").expect("approved");
    assert_eq!(landed.get(), at.get() + 1);
    reviewed
}

fn imported_state(room: &Stockroom) -> (i64, Vec<String>) {
    (
        room.on_hand(room.main(), "bolt"),
        room.labels(room.main(), "bolt"),
    )
}

#[test]
fn an_archive_imports_onto_a_restored_home_and_approves_the_same_merge_through_reopen() {
    let room = Stockroom::open(Some(home_path("archive-round-trip")), 0);
    room.edit(room.main(), "bolt", retitle("shared bolt"));
    let (origin, path) = SharedOrigin::save(room);
    let source = Stockroom::open(Some(path), 0);
    let (archive, proposal) = offline_review(&source);
    let expected = {
        let reviewed = digest(&source, &proposal);
        let at = super::reviewing::head(&source, source.main());
        approve(&source, &proposal, reviewed, at, "at-source").expect("approved at the source");
        imported_state(&source)
    };
    assert_eq!(expected.0, 105);

    let target = origin.restore(source);
    let first = approve_imported(&target, &archive);
    assert_eq!(imported_state(&target), expected);
    let imports = audited(&target, BranchAuditOperation::ImportReviewArchive);
    assert_eq!(imports, [("owner".to_owned(), None)], "one audited import");

    let again = origin.restore(target.reopened());
    assert_eq!(approve_imported(&again, &archive), first, "deterministic");
    let again = again.reopened();
    assert_eq!(imported_state(&again), expected);
    assert_eq!(
        audited(&again, BranchAuditOperation::ImportReviewArchive).len(),
        1
    );
}

#[test]
fn a_memory_home_imports_its_own_deleted_review_and_another_home_refuses_it() {
    let room = Stockroom::open(None, 0);
    room.edit(room.main(), "bolt", retitle("shared bolt"));
    let (archive, proposal) = offline_review(&room);
    let unrelated = Stockroom::open(None, 0);
    unrelated.edit(unrelated.main(), "bolt", retitle("shared bolt"));
    let refused = import(&unrelated, archive.bytes(), archive.digest())
        .err()
        .expect("refused");
    assert!(
        matches!(
            refused,
            BranchDenial::Merge(MergeDenial::ReviewArchiveFrontierMissing)
        ),
        "{refused:?}"
    );
    assert_eq!(
        audited(&unrelated, BranchAuditOperation::ImportReviewArchive),
        [(
            "owner".to_owned(),
            Some("query.execution.branch_merge.review_archive_frontier_missing".to_owned())
        )]
    );

    let held = import(&room, archive.bytes(), archive.digest())
        .err()
        .expect("refused");
    assert!(
        matches!(held, BranchDenial::Merge(MergeDenial::ReviewArchiveHeld)),
        "the Home holds the source's own commits: {held:?}"
    );
    proposal
        .cancel(&room.session())
        .map_err(|(_, denial)| denial)
        .unwrap();
    room.session()
        .branches()
        .delete_branch(&named("offline"))
        .unwrap();
    approve_imported(&room, &archive);
    assert_eq!(
        imported_state(&room),
        (105, vec!["cold".to_owned(), "heavy".to_owned()])
    );
}
