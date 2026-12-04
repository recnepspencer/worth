//! A coded payload fails closed: a damaged seal, a malformed or out-of-range
//! back-reference, a coding of other bytes, a valid but non-canonical coding,
//! or a frame of an older format version each refuse before any owner exists.
use super::*;
use super::{authored_text, exported, indexed_entity, write};
use crate::canonical_commit_frame::{coded_frame, is_coded, logical_frame, logical_payload};
use worth_relational::facade::durability::{
    RecoveryFailureClass, RelationalCanonicalCommitArtifactFrameRefusal as FrameRefusal,
    RelationalCanonicalCommitArtifactRefusal as ReadRefusal, RelationalRecoveryStop,
};

const PREFIX: usize = 66 + 33;
/// One literal byte, then a 128-byte copy reaching 200 bytes back.
const OUT_OF_RANGE: [u8; 8] = [0x01, b'x', 0x80, 0x01, 0xc8, 0x01, 0x00, 0x00];

fn coded(request: &ExecutionRequest<'_, '_>) -> Vec<u8> {
    let runtime = memory_runtime();
    let entity = indexed_entity(request, &runtime, "refused-subject");
    write(request, &runtime, entity, &authored_text(9, 64 * 1024));
    let frame = exported(request, &runtime).pop().unwrap();
    assert!(is_coded(frame.as_bytes()));
    frame.as_bytes().to_vec()
}

#[test]
fn a_damaged_coded_payload_fails_its_seal_before_decoding() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let mut frame = coded(request);
    let middle = PREFIX + (frame.len() - PREFIX) / 2;
    frame[middle] ^= 0xff;
    assert!(matches!(
        Artifact::from_untrusted_bytes(frame.clone()),
        Err(FrameRefusal::SealMismatch)
    ));
    assert!(matches!(
        Artifact::readmit(&frame, request),
        Err(ReadRefusal::Frame(FrameRefusal::SealMismatch))
    ));
}

#[test]
fn a_frame_of_an_older_format_version_is_refused_as_unsupported() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let coded = coded(request);
    for carriage in [logical_frame(&coded), coded] {
        for version in [12_u16, 13] {
            let mut frame = carriage.clone();
            frame[8..10].copy_from_slice(&version.to_le_bytes());
            assert!(matches!(
                Artifact::from_untrusted_bytes(frame.clone()),
                Err(FrameRefusal::UnsupportedVersion(_))
            ));
            assert!(matches!(
                Artifact::readmit(&frame, request),
                Err(ReadRefusal::Frame(FrameRefusal::UnsupportedVersion(_)))
            ));
        }
    }
}

#[test]
fn an_out_of_range_back_reference_refuses_as_malformed() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let frame = coded_frame(&coded(request), &OUT_OF_RANGE);
    Artifact::from_untrusted_bytes(frame.clone()).expect("the seal itself is intact");
    assert!(matches!(
        Artifact::readmit(&frame, request),
        Err(ReadRefusal::Frame(FrameRefusal::InvalidPayloadShape))
    ));
}

#[test]
fn a_sealed_coding_of_other_bytes_fails_the_logical_digest() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let frame = coded(request);
    let mut operations = frame[PREFIX..].to_vec();
    // Change one authored letter inside the value's single stored literal.
    let value = authored_text(9, 64 * 1024);
    let needle = &value.as_bytes()[..64];
    let at = operations
        .windows(needle.len())
        .position(|window| window == needle)
        .unwrap();
    operations[at] = if operations[at] == b'a' { b'b' } else { b'a' };
    assert!(matches!(
        Artifact::readmit(&coded_frame(&frame, &operations), request),
        Err(ReadRefusal::Frame(FrameRefusal::DigestMismatch { .. }))
    ));
}

#[test]
fn a_valid_noncanonical_coding_refuses_after_exact_expansion() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let frame = coded(request);
    let logical = logical_payload(&frame);
    let mut literal_only = Vec::new();
    let mut length = logical.len();
    loop {
        let byte = (length & 0x7f) as u8;
        length >>= 7;
        literal_only.push(byte | if length == 0 { 0 } else { 0x80 });
        if length == 0 {
            break;
        }
    }
    literal_only.extend_from_slice(&logical);
    literal_only.push(0);
    let noncanonical = coded_frame(&frame, &literal_only);
    assert_eq!(logical_payload(&noncanonical), logical);
    assert!(matches!(
        Artifact::readmit(&noncanonical, request),
        Err(ReadRefusal::NonCanonicalPayload)
    ));
}

#[test]
fn recovery_refuses_a_damaged_coded_frame_as_a_corrupt_canonical_artifact() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let medium = TestDurableMedium::new();
    let runtime = durable_runtime(&medium);
    let entity = indexed_entity(request, &runtime, "recovered-subject");
    write(request, &runtime, entity, &authored_text(10, 64 * 1024));
    let published = medium.committed_artifacts().unwrap().pop().unwrap();
    assert!(is_coded(published.as_bytes()));
    let damaged = coded_frame(published.as_bytes(), &OUT_OF_RANGE);
    medium.replace_artifact(Artifact::from_untrusted_bytes(damaged).unwrap());
    let refused = durable_runtime(&TestDurableMedium::new())
        .durability()
        .recovery_plan_from_source(
            request,
            medium.recovery_source(),
            RecoveryVerificationMode::NormalRecoveryVerification,
        )
        .expect_err("a damaged coded frame is refused before service");
    let RelationalRecoveryStop::Durability(error) = refused else {
        panic!("expected a typed durable refusal, got {refused:?}");
    };
    assert_eq!(error.class, RecoveryFailureClass::CorruptCanonicalArtifact);
}
