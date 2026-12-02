//! Replay the archives emitted by the public Host content export court.

use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_query_cert_replay::facade::{
    replay_review_archive, ReplayedReviewArchive, ReviewArchiveReplayDenial,
};
use worth_query_package_archive::facade::{
    decode_review_archive, decode_review_branch_delta, encode_review_archive,
    encode_review_branch_delta, verify_review_archive, WorthQueryArchiveBranchDelta,
    WorthQueryArchiveContent, WorthQueryPackageArchiveLimits, WorthQueryReviewArchiveExpectations,
    WorthQueryReviewArchiveSections, WorthQueryUntrustedReviewArchive,
};

#[test]
#[ignore = "requires the Memory and Directory archives emitted by a_content_review_exports_on_both_media"]
fn reconstruct_host_export_and_refuse_incomplete_content() {
    let dir = std::path::PathBuf::from(std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR").unwrap());
    for medium in ["Memory", "Directory"] {
        let archive = std::fs::read(dir.join(format!("review_content_{medium}.wqar"))).unwrap();
        reconstruct(&archive);
    }
}

fn reconstruct(bytes: &[u8]) {
    let cancel = CancellationSource::new();
    let serial = SerialRequest::from_memory(SerialMemoryBudget::new(None), cancel.token(), None);
    let execution = ExecutionRequest::serial(&serial);
    let limits = WorthQueryPackageArchiveLimits::DEFAULT;
    let source = decode_review_archive(bytes, limits).unwrap();
    let sections = source.sections();
    verify_review_archive(&source, &observed_at_export(&source)).unwrap();
    let mut delta = decode_review_branch_delta(sections.branch_delta, limits).unwrap();

    let replay = |delta: &WorthQueryArchiveBranchDelta<'_>| {
        replay_review_archive(
            &execution,
            delta
                .commits
                .iter()
                .flat_map(|commit| commit.authored_bodies.iter().copied())
                .collect::<Vec<_>>()
                .into_iter(),
            delta
                .content
                .iter()
                .map(|entry| (entry.identity, entry.frame)),
        )
    };
    let coordinates = |replayed: &ReplayedReviewArchive| {
        replayed
            .native
            .iter()
            .flatten()
            .map(|commit| (commit.commit_id(), commit.position()))
            .collect::<Vec<_>>()
    };
    let first = replay(&delta).unwrap();
    let second = replay(&delta).unwrap();
    assert_eq!(coordinates(&first), coordinates(&second));
    assert_eq!(first.content, second.content);
    assert_eq!(first.content.len(), 1);
    let payload = b"offline authored binary\0\xff";
    assert!(first.content[0]
        .bytes()
        .windows(payload.len())
        .any(|frame| frame == payload));

    // Admit each edited transport as a distinct fixture to exercise the
    // independent Native checks for complete, content-addressed payloads.
    let must_refuse_content = |delta: &WorthQueryArchiveBranchDelta<'_>| {
        let branch_delta = encode_review_branch_delta(delta, limits).unwrap();
        let bytes = encode_review_archive(
            WorthQueryReviewArchiveSections {
                branch_delta: &branch_delta,
                ..sections
            },
            limits,
        )
        .unwrap();
        let edited = decode_review_archive(&bytes, limits).unwrap();
        verify_review_archive(&edited, &observed_at_export(&edited)).unwrap();
        let delta = decode_review_branch_delta(edited.sections().branch_delta, limits).unwrap();
        assert!(matches!(
            replay(&delta),
            Err(ReviewArchiveReplayDenial::Content(_))
        ));
    };
    let original = delta.content.pop().unwrap();
    must_refuse_content(&delta);
    let mut corrupt = original.frame.to_vec();
    *corrupt.last_mut().unwrap() ^= 1;
    delta.content.push(WorthQueryArchiveContent {
        frame: &corrupt,
        ..original
    });
    must_refuse_content(&delta);
}

fn observed_at_export(
    archive: &WorthQueryUntrustedReviewArchive<'_>,
) -> WorthQueryReviewArchiveExpectations {
    WorthQueryReviewArchiveExpectations {
        archive_digest: *archive.archive_digest(),
        packet_digest: *archive.packet_digest(),
        program_epoch: archive.sections().program_epoch,
    }
}
