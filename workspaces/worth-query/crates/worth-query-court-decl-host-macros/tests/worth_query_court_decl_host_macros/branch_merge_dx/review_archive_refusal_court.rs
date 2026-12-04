//! S24 / M19: an archive that was altered, sealed for another program, or
//! forged by its source is refused whole, audited, and leaves nothing behind, on
//! each medium.
use worth_query_host::facade::audit::BranchAuditOperation;
use worth_query_host::facade::branches::{MergeDenial, ReviewArchive, ReviewArchiveDigest};

use super::archive_transport::{resealed, sections};
use super::review_archive_court::{audited, import, offline_review, SharedOrigin};
use super::reviewing::{head, retitle};
use super::*;

fn archive_denial(denial: &BranchDenial) -> Option<String> {
    match denial {
        BranchDenial::ReviewArchive(cause) => Some(format!("{:?}", cause.kind())),
        _ => None,
    }
}

/// Every refused import leaves the target where it was, no branch of its own,
/// and one audited refusal.
fn refuses_whole(room: &Stockroom, bytes: &[u8], digest: ReviewArchiveDigest) -> BranchDenial {
    let before = head(room, room.main());
    let audits = audited(room, BranchAuditOperation::ImportReviewArchive).len();
    let refused = import(room, bytes, digest).err().expect("refused");
    assert_eq!(head(room, room.main()), before, "{refused:?} moves nothing");
    let listed = room
        .session()
        .branches()
        .list_branches(None, std::num::NonZeroUsize::new(64).unwrap())
        .unwrap();
    assert!(
        listed
            .branches()
            .iter()
            .all(|entry| !entry.name().starts_with("import-")),
        "{refused:?} keeps no imported branch"
    );
    let after = audited(room, BranchAuditOperation::ImportReviewArchive);
    assert_eq!(after.len(), audits + 1);
    assert!(after.last().unwrap().1.is_some(), "the refusal is audited");
    refused
}

/// A Home holding the history an offline review stands on but not the review's
/// branch, and the review's archive. On Directory it is a restored copy of the
/// source Home; on Memory the source itself, once the review is cancelled and
/// its branch deleted.
pub(super) fn importer(directory: bool, label: &str) -> (Stockroom, ReviewArchive) {
    if directory {
        let room = Stockroom::open(Some(home_path(label)), 0);
        room.edit(room.main(), "bolt", retitle("shared bolt"));
        let (origin, path) = SharedOrigin::save(room);
        let source = Stockroom::open(Some(path), 0);
        let (archive, _) = offline_review(&source);
        return (origin.restore(source), archive);
    }
    let room = Stockroom::open(None, 0);
    room.edit(room.main(), "bolt", retitle("shared bolt"));
    let (archive, proposal) = offline_review(&room);
    proposal
        .cancel(&room.session())
        .map_err(|(_, denial)| denial)
        .expect("the review is cancelled");
    room.session()
        .branches()
        .delete_branch(&named("offline"))
        .expect("its branch is deleted");
    (room, archive)
}

#[test]
fn tampered_wrong_epoch_and_forged_archives_are_refused_without_effect() {
    for directory in [false, true] {
        refused_without_effect(directory);
    }
}

fn refused_without_effect(directory: bool) {
    let (target, archive) = importer(directory, "archive-refusals");
    let (packet, delta) = sections(&archive);

    // One bit in transit.
    let mut flipped = archive.bytes().to_vec();
    let middle = flipped.len() / 2;
    flipped[middle] ^= 1;
    let refused = refuses_whole(&target, &flipped, archive.digest());
    assert_eq!(
        archive_denial(&refused).as_deref(),
        Some("ArchiveChecksumMismatch")
    );
    for end in [0, 9, archive.bytes().len() - 1] {
        let truncated = refuses_whole(&target, &archive.bytes()[..end], archive.digest());
        assert!(archive_denial(&truncated).is_some(), "{truncated:?}");
    }

    // A whole archive resealed by someone else does not carry the trusted digest.
    let mut body = delta.clone();
    let last = body.len() - 1;
    body[last] ^= 1;
    let resealed_delta = resealed(&archive, None, (&packet, &body));
    let refused = refuses_whole(&target, &resealed_delta.bytes, archive.digest());
    assert_eq!(
        archive_denial(&refused).as_deref(),
        Some("ReviewArchiveIdentityMismatch")
    );

    // A source that seals another program's epoch.
    let epoch = resealed(&archive, Some([7; 32]), (&packet, &delta));
    let refused = refuses_whole(&target, &epoch.bytes, epoch.digest);
    assert_eq!(
        archive_denial(&refused).as_deref(),
        Some("ReviewProgramEpochMismatch")
    );

    // A source that seals a packet its delta does not make.
    let mut lying = packet.clone();
    let at = lying
        .windows(5)
        .position(|bytes| bytes == b"bolt\0")
        .unwrap_or(lying.len() - 2);
    lying[at] ^= 1;
    let forged = resealed(&archive, None, (&lying, &delta));
    let refused = refuses_whole(&target, &forged.bytes, forged.digest);
    assert!(
        matches!(
            refused,
            BranchDenial::Merge(MergeDenial::ReviewArchiveForged)
        ),
        "{refused:?}"
    );

    // A source that alters an authored commit.
    let forged = resealed(&archive, None, (&packet, &body));
    let refused = refuses_whole(&target, &forged.bytes, forged.digest);
    assert!(
        matches!(
            refused,
            BranchDenial::Merge(MergeDenial::ReviewArchiveForged | MergeDenial::Content(_))
        ),
        "{refused:?}"
    );

    // The genuine archive still imports once the forgeries are refused.
    let target = target.reopened();
    let _imported =
        import(&target, archive.bytes(), archive.digest()).expect("the genuine archive imports");

    // Its digest answers its review only for its own bytes.
    let refused = import(&target, &flipped, archive.digest())
        .err()
        .expect("altered bytes under an imported digest");
    assert_eq!(
        archive_denial(&refused).as_deref(),
        Some("ArchiveChecksumMismatch")
    );
    let refused = import(&target, &resealed_delta.bytes, archive.digest())
        .err()
        .expect("other bytes under an imported digest");
    assert_eq!(
        archive_denial(&refused).as_deref(),
        Some("ReviewArchiveIdentityMismatch")
    );
}

#[test]
fn a_moved_target_refuses_the_archive_and_keeps_its_own_history() {
    for directory in [false, true] {
        let (target, archive) = importer(directory, "archive-moved-target");
        target.edit(target.main(), "nut", retitle("wing nut"));
        let refused = refuses_whole(&target, archive.bytes(), archive.digest());
        assert!(
            matches!(refused, BranchDenial::ReviewedTargetMoved { .. }),
            "{refused:?}"
        );
        assert_eq!(target.item(target.main(), "nut").unwrap().title, "wing nut");
    }
}

/// S4: a Home whose history shares no commit with the archive's source has no
/// frontier to stand the archive on. The empty intersection refuses it whole,
/// as a missing frontier, on each medium.
#[test]
fn an_archive_from_a_home_with_no_shared_history_is_refused_whole() {
    for directory in [false, true] {
        let path = |label: &str| directory.then(|| home_path(label));
        let source = Stockroom::open(path("archive-disjoint-source"), 0);
        source.edit(source.main(), "bolt", retitle("shared bolt"));
        let (archive, _) = offline_review(&source);
        let unrelated = Stockroom::open(path("archive-disjoint-target"), 0);
        unrelated.edit(unrelated.main(), "bolt", retitle("shared bolt"));
        let refused = refuses_whole(&unrelated, archive.bytes(), archive.digest());
        assert!(
            matches!(
                refused,
                BranchDenial::Merge(MergeDenial::ReviewArchiveFrontierMissing)
            ),
            "directory {directory}: {refused:?}"
        );
    }
}

#[test]
fn an_unfunded_archive_leaves_no_imported_branch() {
    use std::num::NonZeroUsize;
    use worth_foundational::facade::ExecutionBudget;
    use worth_relational::facade::transactions::RelationalExecutionDenialCause as Execution;

    let (room, archive) = importer(false, "archive-memory");
    let before = head(&room, room.main());
    let session = room.session();
    let work = session
        .policy()
        .accounting()
        .and_then(|budget| budget.work_ceiling());
    let session = session.with_budget(ExecutionBudget::new(
        NonZeroUsize::MIN,
        Some(archive.bytes().len() as u64),
        work,
    ));
    let refusal = session
        .branches()
        .import_review_archive(archive.bytes(), archive.digest())
        .err()
        .expect("the expanded archive cannot fit its wire-sized budget");
    assert!(
        matches!(
            refusal,
            BranchDenial::Merge(MergeDenial::Read(
                Execution::DeclaredMemoryExhausted { .. }
                    | Execution::PolicyMemoryExhausted { .. }
                    | Execution::ProcessMemoryExhausted { .. }
            ))
        ),
        "{refusal:?}"
    );
    assert_eq!(head(&room, room.main()), before);
    assert!(room
        .session()
        .branches()
        .list_branches(None, NonZeroUsize::new(16).unwrap())
        .unwrap()
        .branches()
        .iter()
        .all(|entry| !entry.name().starts_with("import-")));
    assert!(import(&room, archive.bytes(), archive.digest()).is_ok());
}

#[test]
fn an_unfunded_export_preserves_the_sealed_review_for_retry() {
    use std::num::NonZeroUsize;
    use worth_foundational::facade::ExecutionBudget;
    use worth_relational::facade::transactions::RelationalExecutionDenialCause as Execution;

    let room = Stockroom::open(None, 0);
    let (archive, review) = offline_review(&room);
    let before = head(&room, room.main());
    let session = room.session();
    let work = session
        .policy()
        .accounting()
        .and_then(|budget| budget.work_ceiling());
    let capped = session.with_budget(ExecutionBudget::new(
        NonZeroUsize::MIN,
        Some(archive.bytes().len() as u64),
        work,
    ));
    let denied = capped
        .branches()
        .export_review_archive(review.id())
        .unwrap_err();
    assert!(
        matches!(
            denied,
            BranchDenial::Merge(MergeDenial::Read(
                Execution::DeclaredMemoryExhausted { .. }
                    | Execution::PolicyMemoryExhausted { .. }
                    | Execution::ProcessMemoryExhausted { .. }
            ))
        ),
        "{denied:?}"
    );
    assert_eq!(head(&room, room.main()), before);
    assert_eq!(
        room.session()
            .branches()
            .export_review_archive(review.id())
            .unwrap(),
        archive
    );
}
