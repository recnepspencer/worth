use worth_query_package_archive::facade::{
    decode_review_archive, encode_review_archive, verify_review_archive,
    WorthQueryPackageArchiveDenialKind as Kind, WorthQueryPackageArchiveLimits as Limits,
    WorthQueryReviewArchiveExpectations as Expectations,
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
