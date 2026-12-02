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

/// The import of `archive`, and a branch cut from it with an edit of its own.
fn neither_travels_again(room: &Stockroom, archive: &ReviewArchive) {
    let imported = import(room, archive.bytes(), archive.digest()).expect("imported");
    let not_portable = |refused: Result<ReviewArchive, BranchDenial>| {
        let refused = refused.err().expect("an imported source never exports");
        assert!(
            matches!(
                refused,
                BranchDenial::Merge(MergeDenial::ReviewSourceNotPortable(Unportable::Imported))
            ),
            "{refused:?}"
        );
    };
    let session = room.session();
    not_portable(session.branches().export_review_archive(imported.id()));
    let name = format!(
        "import-{}",
        archive
            .digest()
            .bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    let descendant = room.cut(room.branch(&name), "after-import");
    room.edit(descendant, "nut", retitle("wing nut"));
    let main = room.main();
    let proposal = proposed(propose(room, main, descendant, "after-import"));
    not_portable(session.branches().export_review_archive(proposal.id()));
}

#[test]
fn an_imported_review_and_a_branch_cut_from_it_never_export_again() {
    let room = Stockroom::open(Some(home_path("archive-reexport")), 0);
    room.edit(room.main(), "bolt", retitle("shared bolt"));
    let (origin, path) = SharedOrigin::save(room);
    let source = Stockroom::open(Some(path), 0);
    let (archive, _) = offline_review(&source);
    let target = origin.restore(source);
    neither_travels_again(&target, &archive);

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
    neither_travels_again(&memory, &archive);
}
