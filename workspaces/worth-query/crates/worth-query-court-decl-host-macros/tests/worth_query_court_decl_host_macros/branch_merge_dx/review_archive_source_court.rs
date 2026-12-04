//! S24: what an archive carries of its source. A merge inside the source travels
//! and imports as a merge; what a Home imported never travels again.
use worth_query_host::facade::branches::{
    MergeDenial, MergeProposal, ReviewArchive, UnportableSource as Unportable,
};

use super::review_archive_court::{import, offline_review, SharedOrigin};
use super::reviewing::{approve, digest, head, propose, proposed, retitle};
use super::*;

fn exported(room: &Stockroom, proposal: &MergeProposal<StockSchema>) -> ReviewArchive {
    let session = room.session();
    let archive = session.branches().export_review_archive(proposal.id());
    archive.expect("the review exports")
}

fn state(room: &Stockroom) -> (i64, Vec<String>, String) {
    let main = room.main();
    let title = room.item(main, "bolt").unwrap().title;
    (room.on_hand(main, "bolt"), room.labels(main, "bolt"), title)
}

#[test]
fn a_source_that_merged_another_branch_imports_and_approves_the_same_merge() {
    let room = Stockroom::open(Some(home_path("archive-inner-merge")), 0);
    room.edit(room.main(), "bolt", retitle("shared bolt"));
    let (origin, path) = SharedOrigin::save(room);
    let source = Stockroom::open(Some(path), 0);
    let main = source.main();
    let inbound = source.cut(main, "inbound");
    source.edit(inbound, "bolt", Edit::Label("cold".to_owned()));
    let offline = source.cut(main, "offline");
    source.edit(offline, "bolt", Edit::Receive(5));
    source.merged(offline, inbound);
    source.edit(offline, "bolt", Edit::Receive(2));
    let proposal = proposed(propose(&source, main, offline, "inner-merge"));
    let archive = exported(&source, &proposal);
    let at = head(&source, main);
    let reviewed = digest(&source, &proposal);
    approve(&source, &proposal, reviewed, at, "at-source").expect("approved at the source");
    let expected = state(&source);
    assert_eq!((expected.0, expected.1.len()), (107, 2));

    let target = origin.restore(source);
    let at = head(&target, target.main());
    let imported = import(&target, archive.bytes(), archive.digest()).expect("imported");
    let reviewed = digest(&target, &imported);
    approve(&target, &imported, reviewed, at, "imported").expect("approved");
    assert_eq!(state(&target), expected);
    let target = target.reopened();
    assert_eq!(state(&target), expected);
}

fn import_branch(archive: &ReviewArchive) -> String {
    let digest = archive.digest().bytes();
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("import-{hex}")
}

fn not_portable(refused: Result<ReviewArchive, BranchDenial>) {
    let refused = refused.err().expect("an imported source never exports");
    assert!(
        matches!(
            refused,
            BranchDenial::Merge(MergeDenial::ReviewSourceNotPortable(Unportable::Imported))
        ),
        "{refused:?}"
    );
}

/// Import `archive`, cut a branch from it with an edit of its own, reopen, and
/// refuse to export either again.
fn neither_travels_again(room: Stockroom, archive: &ReviewArchive) {
    let imported = import(&room, archive.bytes(), archive.digest())
        .expect("imported")
        .id();
    let descendant = room.cut(room.branch(&import_branch(archive)), "after-import");
    room.edit(descendant, "nut", retitle("wing nut"));
    let main = room.main();
    let proposal = proposed(propose(&room, main, descendant, "after-import")).id();
    let room = room.reopened();
    let session = room.session();
    not_portable(session.branches().export_review_archive(imported));
    not_portable(session.branches().export_review_archive(proposal));
}

#[test]
fn an_imported_review_and_a_branch_cut_from_it_never_export_again() {
    let room = Stockroom::open(Some(home_path("archive-reexport")), 0);
    room.edit(room.main(), "bolt", retitle("shared bolt"));
    let (origin, path) = SharedOrigin::save(room);
    let source = Stockroom::open(Some(path), 0);
    let (archive, _) = offline_review(&source);
    neither_travels_again(origin.restore(source), &archive);

    let memory = Stockroom::open(None, 0);
    memory.edit(memory.main(), "bolt", retitle("shared bolt"));
    let (archive, proposal) = offline_review(&memory);
    proposal
        .cancel(&memory.session())
        .map_err(|(_, denial)| denial)
        .unwrap();
    memory
        .session()
        .branches()
        .delete_branch(&named("offline"))
        .unwrap();
    neither_travels_again(memory, &archive);
}

/// An unedited branch cut from the import, once the import's review is
/// cancelled and its branch deleted, still spans what the import authored.
fn unedited_child_of_a_deleted_import_does_not_travel(room: &Stockroom, archive: &ReviewArchive) {
    let imported = import(room, archive.bytes(), archive.digest()).expect("imported");
    let name = import_branch(archive);
    let unedited = room.cut(room.branch(&name), "unedited-import");
    let session = room.session();
    imported
        .cancel(&session)
        .map_err(|(_, denial)| denial)
        .unwrap();
    session.branches().delete_branch(&named(&name)).unwrap();
    let main = room.main();
    let proposal = proposed(propose(room, main, unedited, "unedited-import"));
    not_portable(session.branches().export_review_archive(proposal.id()));
}

#[test]
fn an_unedited_branch_carries_the_commits_of_its_deleted_parent() {
    let room = Stockroom::open(Some(home_path("archive-spliced-parent")), 0);
    room.edit(room.main(), "bolt", retitle("shared bolt"));
    let (origin, path) = SharedOrigin::save(room);
    let source = Stockroom::open(Some(path), 0);
    let main = source.main();
    let feature = source.cut(main, "feature");
    source.edit(feature, "bolt", Edit::Receive(5));
    let unedited = source.cut(feature, "unedited");
    let session = source.session();
    session.branches().delete_branch(&named("feature")).unwrap();
    let proposal = proposed(propose(&source, main, unedited, "spliced-parent"));
    let archive = exported(&source, &proposal);
    drop(session);

    let target = origin.restore(source);
    unedited_child_of_a_deleted_import_does_not_travel(&target, &archive);
    let target = origin.restore(target);
    let at = head(&target, target.main());
    let imported = import(&target, archive.bytes(), archive.digest()).expect("imported");
    let reviewed = digest(&target, &imported);
    approve(&target, &imported, reviewed, at, "spliced").expect("approved");
    assert_eq!(target.on_hand(target.main(), "bolt"), 105);
}

#[test]
fn a_picked_and_reverted_source_round_trips_through_ordinary_import() {
    let room = Stockroom::open(Some(home_path("archive-patches")), 0);
    room.edit(room.main(), "bolt", retitle("shared bolt"));
    let (origin, path) = SharedOrigin::save(room);
    let source = Stockroom::open(Some(path), 0);
    let main = source.main();
    let offline = source.cut(main, "offline");
    source.cut(main, "incoming");
    let picked = source.commit("incoming", "bolt", Edit::Receive(5));
    source.picked("offline", &picked);
    let temporary = source.commit("offline", "bolt", Edit::Adjust(9));
    source.reverted("offline", &temporary);
    let proposal = proposed(propose(&source, main, offline, "patches"));
    let archive = exported(&source, &proposal);
    let target = origin.restore(source);
    let at = head(&target, target.main());
    // The outer archive can be re-signed while the inner Native frame is
    // invalid. Admission must refuse before opening an import branch.
    let (packet, mut delta) = super::archive_transport::sections(&archive);
    let last = delta.len() - 1;
    delta[last] ^= 1;
    let forged = super::archive_transport::resealed(&archive, None, (&packet, &delta));
    assert!(matches!(
        import(&target, &forged.bytes, forged.digest),
        Err(BranchDenial::Merge(MergeDenial::ReviewArchiveForged))
    ));
    assert!(target
        .session()
        .branches()
        .list_branches(None, std::num::NonZeroUsize::new(32).unwrap())
        .unwrap()
        .branches()
        .iter()
        .all(|branch| !branch.name().starts_with("import-")));
    let imported =
        import(&target, archive.bytes(), archive.digest()).expect("Patch source imports");
    let reviewed = digest(&target, &imported);
    approve(&target, &imported, reviewed, at, "land-patches").expect("Patch review lands");
    let reopened = target.reopened();
    assert_eq!(reopened.on_hand(reopened.main(), "bolt"), 105);
    assert_eq!(reopened.balance("main", "bolt"), 0);
}
