//! The production decoder rejects damaged seals and malformed table references.
use super::*;
use super::{authored_text, exported, indexed_entity, write};
use crate::canonical_commit_frame::{frame_tokens, is_normalized_smaller, logical_payload, TOKENS};
use worth_relational::facade::durability::{
    RecoveryFailureClass, RelationalCanonicalCommitArtifactFrameRefusal as FrameRefusal,
    RelationalCanonicalCommitArtifactRefusal as ReadRefusal, RelationalRecoveryStop,
};

// A map whose first key claims an index before any declaration.
const OUT_OF_RANGE: [u8; 4] = [0x81, 0xc1, 0, 0xc0];

fn normalized(request: &ExecutionRequest<'_, '_>) -> Vec<u8> {
    let runtime = memory_runtime();
    let entity = indexed_entity(request, &runtime, "refused-subject");
    write(request, &runtime, entity, &authored_text(9, 64 * 1024));
    let frame = exported(request, &runtime).pop().unwrap();
    assert!(is_normalized_smaller(frame.as_bytes()));
    frame.as_bytes().to_vec()
}

#[test]
fn a_damaged_normalized_payload_fails_its_seal_before_decoding() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let mut frame = normalized(request);
    let middle = TOKENS + (frame.len() - TOKENS) / 2;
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
fn a_retired_version_is_rejected_before_table_decoding() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let current = normalized(request);
    for version in [12_u16, 13] {
        let mut frame = current.clone();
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

#[test]
fn an_out_of_range_table_reference_refuses_as_malformed() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let frame = frame_tokens(&normalized(request), 8, &OUT_OF_RANGE);
    Artifact::from_untrusted_bytes(frame.clone()).expect("the seal itself is intact");
    assert!(matches!(
        Artifact::readmit(&frame, request),
        Err(ReadRefusal::Frame(FrameRefusal::InvalidPayloadShape))
    ));
}

#[test]
fn a_sealed_table_of_other_values_fails_the_logical_digest() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let frame = normalized(request);
    let mut operations = frame[TOKENS..].to_vec();
    // Change one authored letter inside the value's single stored literal.
    let value = authored_text(9, 64 * 1024);
    let needle = &value.as_bytes()[..64];
    let at = operations
        .windows(needle.len())
        .position(|window| window == needle)
        .unwrap();
    operations[at] = if operations[at] == b'a' { b'b' } else { b'a' };
    assert!(matches!(
        Artifact::readmit(
            &frame_tokens(&frame, logical_payload(&frame).len(), &operations),
            request
        ),
        Err(ReadRefusal::Frame(FrameRefusal::DigestMismatch { .. }))
    ));
}

#[test]
fn a_duplicate_value_declaration_is_rejected() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let frame = normalized(request);
    let logical = logical_payload(&frame);
    let duplicate = frame_tokens(&frame, logical.len(), &logical);
    assert!(matches!(
        Artifact::readmit(&duplicate, request),
        Err(ReadRefusal::Frame(FrameRefusal::InvalidPayloadShape))
    ));
}

#[test]
fn recovery_refuses_a_damaged_normalized_frame_as_a_corrupt_canonical_artifact() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let medium = TestDurableMedium::new();
    let runtime = durable_runtime(&medium);
    let entity = indexed_entity(request, &runtime, "recovered-subject");
    write(request, &runtime, entity, &authored_text(10, 64 * 1024));
    let published = medium.committed_artifacts().unwrap().pop().unwrap();
    assert!(is_normalized_smaller(published.as_bytes()));
    let damaged = frame_tokens(published.as_bytes(), 8, &OUT_OF_RANGE);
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
