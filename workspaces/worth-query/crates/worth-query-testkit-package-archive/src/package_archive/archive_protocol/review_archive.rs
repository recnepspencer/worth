use worth_query_package_archive::facade::{
    decode_review_archive, decode_review_branch_delta, encode_review_archive,
    encode_review_branch_delta, verify_review_archive, WorthQueryArchiveBranchDelta as Delta,
    WorthQueryArchiveCommit as Commit, WorthQueryArchiveCommitOrigin as Origin,
    WorthQueryArchiveFrontier as Frontier, WorthQueryPackageArchiveDenialKind as Kind,
    WorthQueryPackageArchiveLimits as Limits, WorthQueryReviewArchiveExpectations as Expectations,
    WorthQueryReviewArchiveSections as Sections,
};

const SECTIONS: Sections<'static> = Sections {
    program_epoch: [1; 32],
    review_packet: b"sealed review",
    branch_delta: b"source branch delta",
};

pub fn intact_review_archive_is_deterministic_and_expected() {
    let first = encode_review_archive(SECTIONS, Limits::DEFAULT).unwrap();
    let second = encode_review_archive(SECTIONS, Limits::DEFAULT).unwrap();
    assert_eq!(first, second);
    let archive = decode_review_archive(&first, Limits::DEFAULT).unwrap();
    assert_eq!(archive.sections(), SECTIONS);
    let expected = Expectations {
        archive_digest: *archive.archive_digest(),
        packet_digest: *archive.packet_digest(),
        program_epoch: SECTIONS.program_epoch,
    };
    verify_review_archive(&archive, &expected).unwrap();

    let mut trace = String::new();
    for digest_matches in [false, true] {
        for epoch_matches in [false, true] {
            for archive_matches in [true, false] {
                let mut tested = expected;
                if !digest_matches {
                    tested.packet_digest[31] ^= 1;
                }
                if !epoch_matches {
                    tested.program_epoch[31] ^= 1;
                }
                if !archive_matches {
                    tested.archive_digest[31] ^= 1;
                }
                let admitted = verify_review_archive(&archive, &tested);
                use std::fmt::Write as _;
                writeln!(trace, "{{\"digest\":{digest_matches},\"epoch\":{epoch_matches},\"archive\":{archive_matches},\"admitted\":{}}}", admitted.is_ok()).unwrap();
                let expected_denial = match (digest_matches, epoch_matches, archive_matches) {
                    (false, _, _) => Some(Kind::ReviewPacketDigestMismatch),
                    (true, false, _) => Some(Kind::ReviewProgramEpochMismatch),
                    (true, true, false) => Some(Kind::ReviewArchiveIdentityMismatch),
                    (true, true, true) => None,
                };
                assert_eq!(admitted.err().map(|cause| cause.kind()), expected_denial);
            }
        }
    }
    if let Some(dir) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        std::fs::write(
            std::path::PathBuf::from(dir).join("archive_readmission.ndjson"),
            trace,
        )
        .expect("write the real archive gate outcomes");
    }
}

pub fn forged_and_truncated_review_archives_are_denied() {
    let encoded = encode_review_archive(SECTIONS, Limits::DEFAULT).unwrap();
    let archive = decode_review_archive(&encoded, Limits::DEFAULT).unwrap();
    let expected = Expectations {
        archive_digest: *archive.archive_digest(),
        packet_digest: *archive.packet_digest(),
        program_epoch: SECTIONS.program_epoch,
    };
    for length in 0..encoded.len() {
        assert!(decode_review_archive(&encoded[..length], Limits::DEFAULT).is_err());
    }
    let mut tampered = encoded.clone();
    let last = tampered.last_mut().unwrap();
    *last ^= 1;
    assert_eq!(
        decode_review_archive(&tampered, Limits::DEFAULT)
            .unwrap_err()
            .kind(),
        Kind::ArchiveChecksumMismatch,
    );

    let forged = Sections {
        branch_delta: b"forged delta",
        ..SECTIONS
    };
    let forged = encode_review_archive(forged, Limits::DEFAULT).unwrap();
    let forged = decode_review_archive(&forged, Limits::DEFAULT).unwrap();
    assert_eq!(
        verify_review_archive(&forged, &expected)
            .unwrap_err()
            .kind(),
        Kind::ReviewArchiveIdentityMismatch,
    );
}

pub fn review_delta_retains_origin_and_both_parent_edges() {
    let origin = |domain, commit| Origin {
        home_domain: [domain; 32],
        commit,
    };
    let base = origin(1, 0);
    let local = origin(1, 7);
    let remote = origin(2, 7);
    let mut delta = Delta {
        frontiers: vec![Frontier {
            origin: base,
            fingerprint: [9; 32],
        }],
        content: vec![],
        commits: vec![
            Commit {
                origin: local,
                mainline: base,
                merged_source: None,
                authored_body: b"one",
            },
            Commit {
                origin: remote,
                mainline: base,
                merged_source: None,
                authored_body: b"two",
            },
            Commit {
                origin: origin(1, 8),
                mainline: local,
                merged_source: Some(remote),
                authored_body: b"merge",
            },
        ],
    };
    let bytes = encode_review_branch_delta(&delta, Limits::DEFAULT).unwrap();
    assert_eq!(
        decode_review_branch_delta(&bytes, Limits::DEFAULT).unwrap(),
        delta
    );
    for end in 0..bytes.len() {
        assert!(decode_review_branch_delta(&bytes[..end], Limits::DEFAULT).is_err());
    }
    delta.commits.swap(0, 1);
    assert_eq!(
        encode_review_branch_delta(&delta, Limits::DEFAULT)
            .unwrap_err()
            .kind(),
        Kind::NonCanonicalRecordSequence
    );
    delta.commits.swap(0, 1);
    delta.commits[2].merged_source = None;
    assert_eq!(
        encode_review_branch_delta(&delta, Limits::DEFAULT)
            .unwrap_err()
            .kind(),
        Kind::ReviewArchiveDisconnectedDelta
    );
    delta.commits[2].merged_source = Some(origin(3, 7));
    assert_eq!(
        encode_review_branch_delta(&delta, Limits::DEFAULT)
            .unwrap_err()
            .kind(),
        Kind::ReviewArchiveUnknownParent
    );
    delta.commits[1].origin = local;
    assert_eq!(
        encode_review_branch_delta(&delta, Limits::DEFAULT)
            .unwrap_err()
            .kind(),
        Kind::ReviewArchiveDuplicateCommit
    );
}
