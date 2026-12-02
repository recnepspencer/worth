//! S24 / M19: an archive that was altered, sealed for another program, or
//! forged by its source is refused whole, audited, and leaves nothing behind.
use worth_query_host::facade::audit::BranchAuditOperation;
use worth_query_host::facade::branches::{MergeDenial, ReviewArchiveDigest};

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

#[test]
fn tampered_wrong_epoch_and_forged_archives_are_refused_without_effect() {
    let room = Stockroom::open(Some(home_path("archive-refusals")), 0);
    room.edit(room.main(), "bolt", retitle("shared bolt"));
    let (origin, path) = SharedOrigin::save(room);
    let source = Stockroom::open(Some(path), 0);
    let (archive, _) = offline_review(&source);
    let target = origin.restore(source);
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
    let room = Stockroom::open(Some(home_path("archive-moved-target")), 0);
    room.edit(room.main(), "bolt", retitle("shared bolt"));
    let (origin, path) = SharedOrigin::save(room);
    let source = Stockroom::open(Some(path), 0);
    let (archive, _) = offline_review(&source);
    let target = origin.restore(source);
    target.edit(target.main(), "nut", retitle("wing nut"));
    let refused = refuses_whole(&target, archive.bytes(), archive.digest());
    assert!(
        matches!(refused, BranchDenial::ReviewedTargetMoved { .. }),
        "{refused:?}"
    );
    assert_eq!(target.item(target.main(), "nut").unwrap().title, "wing nut");
}
