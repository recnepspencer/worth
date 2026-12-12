use super::{
    bank_expected, pins, AuditVerifier, RecoveryLimits, A, BANK, BANK_END, BANK_START, PUBLIC_A,
};
use crate::suite::fixture::{cli, TempDir};
use std::fs;
use worth_devtools::{EvidenceCoverage, GateEvidence, TrustedAuditPolicy};
use worth_query_host::{CommitId, Derivation, Domain};

fn rejected(bytes: &[u8]) {
    let result = AuditVerifier::new(pins(), RecoveryLimits::default())
        .verify(&mut &bytes[..], bank_expected());
    let error = result.err().expect("tampering must refuse").to_string();
    assert!(!error.contains("transfer") && !error.contains("incident"));
}

#[test]
fn audit_caps_eof_epochs_and_every_signed_axis() {
    let cap = u64::try_from(BANK.len()).expect("size");
    let check = |max_bytes| {
        AuditVerifier::new(
            pins(),
            RecoveryLimits {
                max_bytes,
                ..Default::default()
            },
        )
        .verify(&mut &BANK[..], bank_expected())
    };
    check(cap).expect("exact cap");
    assert!(check(cap - 1).is_err());
    let mut bad = BANK.to_vec();
    bad.get_mut(21..29)
        .expect("length")
        .copy_from_slice(&u64::MAX.to_le_bytes());
    rejected(&bad);
    let trailing = [BANK, b"x"].concat();
    let error = AuditVerifier::new(pins(), RecoveryLimits::default())
        .verify(&mut trailing.as_slice(), bank_expected())
        .err()
        .expect("reject trailing bytes");
    assert!(matches!(error, worth_devtools::Error::AuditPackage(_)));
    rejected(BANK.get(..1129).expect("before final signature"));
    for i in [0, 8, 10, 12, 20, 333, 763, 1128, 1129, 1192] {
        let mut bad = BANK.to_vec();
        *bad.get_mut(i).expect("field") ^= 1;
        rejected(&bad);
    }
    for i in [
        0, 8, 10, 26, 58, 90, 122, 130, 162, 163, 171, 175, 207, 208, 216, 220, 252, 284, 316, 348,
    ] {
        let mut bad = BANK.to_vec();
        *bad.get_mut(772 + i).expect("signed field") ^= 1;
        rejected(&bad);
    }
    let mut revoked = pins();
    revoked.withdraw(A);
    assert!(revoked.pin(A, PUBLIC_A).is_err());
    let mut wrong = TrustedAuditPolicy::default();
    wrong.pin(super::B, PUBLIC_A).expect("wrong epoch");
    for trust in [wrong, revoked, TrustedAuditPolicy::default()] {
        assert!(AuditVerifier::new(trust, Default::default())
            .verify(&mut &BANK[..], bank_expected())
            .is_err());
    }
}

fn digest(bytes: &[u8], offset: usize) -> [u8; 32] {
    bytes
        .get(offset..offset + 32)
        .expect("digest")
        .try_into()
        .expect("width")
}

#[test]
fn audit_rehashed_account_even_with_valid_crc_and_local_range_is_not_witnessed() {
    let mut bytes = BANK.to_vec();
    let account = bytes
        .windows(8)
        .position(|v| v == b"transfer")
        .expect("summary");
    *bytes.get_mut(account).expect("summary byte") ^= 1;
    // The two last ranges of the fixed Bank fixture contain one record
    // each. Checkpoint turnover separates the effect from incarnation.
    let mut previous = digest(&bytes, 2566 + 164);
    let mut parent = digest(&bytes, 2225 + 300);
    for (descriptor, start, len) in [(2566, 15709, 850), (2907, 16577, 123)] {
        let frame = bytes.get_mut(start..start + len).expect("frame");
        let crc = worth_store::crc32c(frame.get(16..).expect("CRC body"));
        frame
            .get_mut(12..16)
            .expect("CRC")
            .copy_from_slice(&crc.to_le_bytes());
        let body = Derivation::new(Domain::AuditRecord)
            .fixed(BANK.get(352..432).expect("scope"))
            .fixed(frame.get(16..29).expect("stamp"))
            .framed(frame.get(32..).expect("payload"))
            .finish();
        bytes
            .get_mut(descriptor + 164..descriptor + 196)
            .expect("predecessor")
            .copy_from_slice(&previous);
        previous = Derivation::new(Domain::AuditLink)
            .fixed(&previous)
            .fixed(&body)
            .finish();
        bytes
            .get_mut(descriptor + 204..descriptor + 236)
            .expect("prefix")
            .copy_from_slice(&previous);
        parent = Derivation::new(Domain::RecoveryRange)
            .fixed(&parent)
            .fixed(bytes.get(descriptor..descriptor + 300).expect("descriptor"))
            .fixed(bytes.get(start..start + len).expect("bundle"))
            .finish();
        bytes
            .get_mut(descriptor + 300..descriptor + 332)
            .expect("digest")
            .copy_from_slice(&parent);
    }
    worth_store::AuditPackage::read(&mut bytes.as_slice(), RecoveryLimits::default())
        .expect("locally consistent");
    rejected(&bytes);
    let mut swapped = BANK.to_vec();
    swapped
        .get_mut(11410..11919)
        .expect("two records")
        .rotate_left(232);
    assert!(matches!(
        AuditVerifier::new(pins(), Default::default())
            .verify(&mut swapped.as_slice(), bank_expected()),
        Err(worth_devtools::Error::AuditRange { after: 13 })
    ));
    let mut missing = BANK.to_vec();
    missing.drain(11919..12057);
    rejected(&missing);
}

#[test]
fn audit_cli_consumes_only_read_only_media_and_external_inputs() {
    let dir = TempDir::new("exam");
    fs::create_dir(&dir.0).expect("dir");
    let package = dir.0.join("package");
    let trust = dir.0.join("pins");
    let interval = dir.0.join("expected");
    fs::write(&package, BANK).expect("media");
    let mut perms = fs::metadata(&package).expect("stat").permissions();
    let original = perms.clone();
    perms.set_readonly(true);
    fs::set_permissions(&package, perms).expect("read-only");
    fs::write(
        &interval,
        [
            BANK_START.as_slice(),
            &BANK_END,
            &13u64.to_le_bytes(),
            &31u64.to_le_bytes(),
        ]
        .concat(),
    )
    .expect("expected");
    let run = || {
        cli(&[
            "audit",
            "verify",
            package.to_str().expect("package"),
            trust.to_str().expect("pins"),
            interval.to_str().expect("interval"),
        ])
    };
    assert_eq!(run(), (2, String::new()));
    fs::write(
        &trust,
        [A.key_id.as_slice(), &1u64.to_le_bytes(), &PUBLIC_A].concat(),
    )
    .expect("pins");
    let (code, text) = run();
    fs::set_permissions(&package, original).expect("restore");
    assert_eq!(code, 0);
    assert!(text.contains("publications=18 unattributed=9"));
    assert!(!text.contains("transfer") && !text.contains("incident"));
    fs::write(&interval, []).expect("lost terminal");
    assert_eq!(run(), (2, String::new()));
}

#[test]
fn audit_wrong_ci_source_or_absent_row_only_refuses_that_claim() {
    let verified = AuditVerifier::new(pins(), RecoveryLimits::default())
        .verify(&mut &BANK[..], bank_expected())
        .expect("history");
    let merge = verified
        .records()
        .iter()
        .find(|p| p.stamp.seq().get() == 25)
        .expect("merge");
    let wrong = GateEvidence {
        target: merge.target.expect("target"),
        source_head: CommitId::from_bytes([0; 32]),
        bases: vec![],
        scope: b"bank".to_vec(),
        producer: None,
        policy_version: None,
    };
    let key = &merge.writes.first().expect("real row").key;
    assert_eq!(
        verified.gate_evidence(25, key, &wrong, |_| unreachable!()),
        EvidenceCoverage::EvidenceUnavailable
    );
    let actual = GateEvidence {
        source_head: merge.source_head.expect("head"),
        ..wrong
    };
    assert_eq!(
        verified.gate_evidence(25, b"absent", &actual, |_| unreachable!()),
        EvidenceCoverage::EvidenceUnavailable
    );
    assert_eq!(verified.summary().publications(), 18);
}

/// Exhaust every six-step schedule of an old or current signed answer.
/// The terminal expectation stays at the successor across retries, even
/// after a valid older answer or a duplicate delivery.
pub(super) fn schedules(old: &[u8], current: &[u8], expected: super::ExpectedInterval) {
    let verifier = AuditVerifier::new(pins(), RecoveryLimits::default());
    for seed in 0..64u64 {
        for step in 0..6 {
            let delivered = seed & (1 << step) != 0;
            let mut media = if delivered { current } else { old };
            let result = verifier.verify(&mut media, expected);
            assert_eq!(result.is_ok(), delivered, "seed {seed} step {step}");
        }
    }
}
