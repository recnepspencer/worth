use super::*;
use crate::facade::durability::{
    RelationalCanonicalCommitArtifactFrameRefusal as FrameRefusal,
    RelationalCanonicalCommitArtifactRefusal as Refusal,
};
use crate::facade::history::CommitId;
use crate::facade::publication::PatchStreamPosition;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelope;

// The frame layout is the artifact's published contract, so these offsets
// are stated independently of the encoder's own constants.
const MAGIC: std::ops::Range<usize> = 0..8;
const VERSION: std::ops::Range<usize> = 8..10;
const POSITION: std::ops::Range<usize> = 10..18;
const COMMIT: std::ops::Range<usize> = 18..26;
const LENGTH: std::ops::Range<usize> = 58..66;
const PAYLOAD_START: usize = 66;

struct ExportedFrame {
    bytes: Vec<u8>,
    position: PatchStreamPosition,
    commit_id: CommitId,
}

/// The newest artifact of a memory-only runtime after two real commits.
fn exported_frame(execution: &ExecutionRequest<'_, '_>) -> ExportedFrame {
    let runtime = runtime_with_test_schema();
    create_entity(execution, &runtime, "refusal-first");
    create_entity(execution, &runtime, "refusal-second");
    let artifact = exported_artifacts(execution, &runtime)
        .pop()
        .expect("committed history exports an artifact");
    Artifact::readmit(artifact.as_bytes(), execution).expect("the untouched frame readmits");
    ExportedFrame {
        position: artifact.position(),
        commit_id: artifact.commit_id(),
        bytes: artifact.as_bytes().to_vec(),
    }
}

fn write_u64(bytes: &mut [u8], field: std::ops::Range<usize>, value: u64) {
    bytes[field].copy_from_slice(&value.to_le_bytes());
}

fn rewrite_payload(frame: &[u8], fields: &[&str], nil_canonical: bool) -> Vec<u8> {
    let mut original = [None; 3];
    let logical = logical_canonical_payload(frame);
    crate::durability::canonical_commit_artifact::borrowed_payload::BorrowedPayload(&logical)
        .frame_fields(|name, raw| {
            let index = match name {
                "position" => 0,
                "canonical" => 1,
                "original_inputs" => 2,
                _ => panic!("fixture requires the v8 source map"),
            };
            original[index] = Some(raw.0);
            Ok(())
        })
        .unwrap();
    let mut output = frame[..PAYLOAD_START].to_vec();
    output.push(0x83);
    for name in fields {
        let index = match *name {
            "position" => 0,
            "canonical" => 1,
            "original_inputs" => 2,
            _ => panic!("fixture only rewrites known fields"),
        };
        output.push(0xa0 | name.len() as u8);
        output.extend_from_slice(name.as_bytes());
        output.extend_from_slice(if index == 1 && nil_canonical {
            &[0xc0]
        } else {
            original[index].unwrap()
        });
    }
    reseal_canonical_commit_frame(&mut output);
    output
}

fn refusal(bytes: &[u8], execution: &ExecutionRequest<'_, '_>) -> Refusal {
    Artifact::readmit(bytes, execution).expect_err("defective artifact must refuse")
}

#[test]
fn frame_defects_refuse_before_decoding_each_with_its_own_refusal() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host_request);
    let frame = exported_frame(execution);
    let payload_len = (frame.bytes.len() - PAYLOAD_START) as u64;

    let mut flipped = frame.bytes.clone();
    *flipped.last_mut().unwrap() ^= 0x01;
    assert!(matches!(
        refusal(&flipped, execution),
        Refusal::Frame(FrameRefusal::SealMismatch)
    ));
    assert!(matches!(
        Artifact::from_untrusted_bytes(flipped),
        Err(FrameRefusal::SealMismatch)
    ));

    let mut wrong_magic = frame.bytes.clone();
    wrong_magic[MAGIC.start] ^= 0xff;
    assert!(matches!(
        refusal(&wrong_magic, execution),
        Refusal::Frame(FrameRefusal::UnrecognizedMagic)
    ));

    for unsupported_version in [1_u16, 2, 3, 4, 5, 6, 7, 9, 12, 13] {
        let mut old = frame.bytes.clone();
        old[VERSION].copy_from_slice(&unsupported_version.to_le_bytes());
        assert!(matches!(
            refusal(&old, execution),
            Refusal::Frame(FrameRefusal::UnsupportedVersion(reason))
                if reason.produced().get() == u32::from(unsupported_version)
        ));
    }

    let truncated_payload = &frame.bytes[..frame.bytes.len() - 1];
    assert!(matches!(
        refusal(truncated_payload, execution),
        Refusal::Frame(FrameRefusal::TruncatedPayload { declared, available })
            if declared == payload_len && available == payload_len - 1
    ));
    assert!(matches!(
        refusal(&frame.bytes[..COMMIT.end], execution),
        Refusal::Frame(FrameRefusal::TruncatedHeader { available }) if available == COMMIT.end
    ));

    // Bytes outside the stored seal fail integrity even if claimed by the
    // enclosing frame. Bytes past the declared length fail framing first.
    let mut payload_tail = frame.bytes.clone();
    payload_tail.push(0xc0);
    write_u64(&mut payload_tail, LENGTH, payload_len + 1);
    assert!(matches!(
        refusal(&payload_tail, execution),
        Refusal::Frame(FrameRefusal::SealMismatch)
    ));

    let mut trailing = frame.bytes.clone();
    trailing.push(0);
    assert!(matches!(
        refusal(&trailing, execution),
        Refusal::Frame(FrameRefusal::TrailingBytes { .. })
    ));
}

#[test]
fn header_rewritten_with_a_recomputed_digest_disagrees_with_the_payload() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host_request);
    let frame = exported_frame(execution);

    let mut moved = logical_canonical_frame(&frame.bytes);
    write_u64(&mut moved, POSITION, frame.position.0 + 1);
    reseal_canonical_commit_frame(&mut moved);
    assert!(matches!(
        refusal(&moved, execution),
        Refusal::PositionDisagreement { header, payload }
            if header.0 == frame.position.0 + 1 && payload == frame.position
    ));

    let mut renamed = logical_canonical_frame(&frame.bytes);
    write_u64(&mut renamed, COMMIT, frame.commit_id.0 + 1);
    reseal_canonical_commit_frame(&mut renamed);
    assert!(matches!(
        refusal(&renamed, execution),
        Refusal::CommitIdDisagreement { header, envelope }
            if header.0 == frame.commit_id.0 + 1 && envelope == frame.commit_id
    ));
}

#[test]
fn intact_frames_with_foreign_payloads_refuse_at_decode_or_canonical_form() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host_request);
    let frame = exported_frame(execution);

    // The v8 commitment map remains valid, but its canonical owner is nil.
    let undecodable = rewrite_payload(
        &frame.bytes,
        &["position", "canonical", "original_inputs"],
        true,
    );
    assert!(matches!(
        refusal(&undecodable, execution),
        Refusal::PayloadDecode { .. }
    ));

    // Equal leaves do not authorize a different canonical map order.
    let padded = rewrite_payload(
        &frame.bytes,
        &["canonical", "position", "original_inputs"],
        false,
    );
    assert!(matches!(
        refusal(&padded, execution),
        Refusal::NonCanonicalPayload
    ));
}

// Resident agreement refusals. A stored seal binds a header digest to the
// stored tokens but cannot show the tokens expand to the payload it names.

const DIGEST: std::ops::Range<usize> = 26..58;
const SEAL_LEN: usize = 32;

/// Two real commits: the older frame and the newer commit's resident owner.
fn frame_and_other_resident(
    execution: &ExecutionRequest<'_, '_>,
) -> (Artifact, std::sync::Arc<CanonicalCommitEnvelope>) {
    let runtime = runtime_with_test_schema();
    create_entity(execution, &runtime, "resident-frame");
    create_entity(execution, &runtime, "resident-other");
    let mut artifacts = exported_artifacts(execution, &runtime);
    let other = runtime.history.positioned_canonical_commits_snapshot();
    artifacts.pop();
    (
        artifacts.pop().unwrap(),
        other.last().unwrap().canonical_arc().clone(),
    )
}

/// SHA-256 of the `canonical` field value inside a frame's logical payload.
fn canonical_field_hash(frame: &[u8]) -> [u8; 32] {
    let payload = logical_canonical_payload(frame);
    let mut leaf = None;
    crate::durability::canonical_commit_artifact::borrowed_payload::BorrowedPayload(&payload)
        .frame_fields(|name, value| {
            if name == "canonical" {
                leaf = Some(<sha2::Sha256 as sha2::Digest>::digest(value.0).into());
            }
            Ok(())
        })
        .unwrap();
    leaf.unwrap()
}

#[test]
fn resident_envelope_leaf_is_the_frame_canonical_field_hash_for_every_retained_commit() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host_request);
    let runtime = memory_runtime_with_mixed_history(execution);
    create_entity_outcome(execution, &runtime, &"x".repeat(192 * 1024));
    let originals = runtime.history.positioned_canonical_commits_snapshot();
    let artifacts = exported_artifacts(execution, &runtime);
    assert_eq!(artifacts.len(), originals.len());
    for (resident, artifact) in originals.iter().zip(&artifacts) {
        assert_eq!(
            artifact
                .resident_envelope_leaf_for_request(resident.canonical_arc(), execution)
                .unwrap(),
            Some(canonical_field_hash(artifact.as_bytes())),
        );
    }
}

#[test]
fn a_resident_owner_its_frame_does_not_encode_is_not_agreed() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host_request);
    let (frame, other) = frame_and_other_resident(execution);
    assert_eq!(
        frame
            .resident_envelope_leaf_for_request(&other, execution)
            .unwrap(),
        None
    );
}

#[test]
fn a_resident_frame_with_non_canonical_outer_framing_of_equal_leaves_is_not_agreed() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host_request);
    let runtime = runtime_with_test_schema();
    create_entity(execution, &runtime, "framing-first");
    create_entity(execution, &runtime, "framing-second");
    let resident = runtime.history.positioned_canonical_commits_snapshot();
    let resident = resident.last().unwrap().canonical_arc();
    let frame = exported_artifacts(execution, &runtime).pop().unwrap();
    let encoded = logical_canonical_payload(frame.as_bytes());
    let permuted = rewrite_payload(
        frame.as_bytes(),
        &["canonical", "position", "original_inputs"],
        false,
    );
    // The same three fields as a map16 and as a str8 first key.
    let reframed = |prefix: &[u8], skip: usize| {
        let mut bytes = frame.as_bytes()[..PAYLOAD_START].to_vec();
        bytes.extend(prefix);
        bytes.extend(&encoded[skip..]);
        reseal_canonical_commit_frame(&mut bytes);
        bytes
    };
    for (case, bytes) in [
        ("permuted keys", permuted),
        ("map16 outer map", reframed(&[0xde, 0, 3], 1)),
        ("str8 field name", reframed(&[0x83, 0xd9, 8], 2)),
    ] {
        assert!(
            matches!(refusal(&bytes, execution), Refusal::NonCanonicalPayload),
            "{case}"
        );
        let candidate = Artifact::from_untrusted_bytes(bytes).expect("the reframed seal is valid");
        assert_eq!(candidate.payload_digest(), frame.payload_digest(), "{case}");
        assert!(
            matches!(
                candidate.resident_envelope_leaf_for_request(resident, execution),
                Err(crate::facade::durability::RelationalRecoveryStop::Durability(_))
            ),
            "{case}"
        );
    }
}

#[test]
fn a_header_resealed_to_name_another_resident_is_refused_by_the_streamed_logical_proof() {
    use sha2::Digest as _;
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host_request);
    let (frame, other) = frame_and_other_resident(execution);
    let named = worth_relational_branch::internal_port::history::commit::payload_commitment::payload_commitment_for_request(
        frame.position(),
        &other,
        execution,
    )
    .unwrap()
    .digest;
    let mut forged = frame.as_bytes().to_vec();
    forged[DIGEST].copy_from_slice(&named);
    let mut seal = sha2::Sha256::new_with_prefix(b"worth.relational.canonical.value-table.v14\0");
    seal.update(&forged[POSITION]);
    seal.update(&forged[COMMIT]);
    seal.update(&forged[DIGEST]);
    seal.update(&forged[PAYLOAD_START + SEAL_LEN..]);
    forged[PAYLOAD_START..PAYLOAD_START + SEAL_LEN].copy_from_slice(&seal.finalize());
    let forged =
        Artifact::from_untrusted_bytes(forged).expect("the resealed frame keeps a valid seal");

    // Without the logical proof, the resident's commitment equals the header.
    assert!(matches!(
        forged.resident_envelope_leaf_for_request(&other, execution),
        Err(crate::facade::durability::RelationalRecoveryStop::Durability(_))
    ));
}
