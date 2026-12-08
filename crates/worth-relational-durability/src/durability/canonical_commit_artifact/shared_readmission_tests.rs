//! Actual source readmission retains data funding through shared and weak owners.

use crate::durability::canonical_commit_artifact::{
    checkpoint_body::readmit_checkpoint_body,
    frame_encoding::{encode_canonical_frame_for_request, encode_prepared_frame_for_request},
    prepared_payload::PreparedOriginalCanonicalPayload,
    verified_frame::VerifiedCanonicalCommitFrame as Frame,
    RelationalCanonicalCommitArtifact,
};
use branch::history::commit::original_payload::RelationalOriginalRootCommitEvidence;
use branch::history::data::canonical_commit_envelope::control_allocation::CanonicalEnvelopeControlAllocation;
use branch::history::data::canonical_commit_envelope::shared::{
    SharedCanonicalCommitEnvelope, SharedCanonicalCommitEnvelopeOwnerPort as _,
};
use branch::history::data::canonical_commit_envelope::tests::envelope_with_patch_and_update_for_test as envelope_with_patch_and_update;
use branch::history::data::canonical_commit_envelope::{
    CanonicalCommitEnvelope, CanonicalCommitEnvelopeFieldsPort as _,
};
use branch::runtime::state::subsystems::history::canonical_publication_routes::position_admission::readmit_positioned_canonical_commit;
use contracts::durability::data::recovery_stop::RelationalRecoveryStop;
use contracts::identity::data::primitives::PartitionId;
use contracts::identity::data::record_ids::EntityId;
use contracts::publication::patch::data::patch_position::PatchStreamPosition;
use contracts::transactions::data::primitives::RecordRef;
use std::sync::Arc;
use worth_execution::{
    CancellationSource, ExecutionRequest, ExecutionRequestArrayBuilder, SerialMemoryBudget,
    SerialRequest,
};
use worth_relational_branch::internal_port as branch;
use worth_relational_contracts::internal_port as contracts;

#[test]
fn shared_readmitted_envelope_clones_keep_the_original_allocation_and_grant_until_last_drop() {
    let source = source_artifact();
    let budget = SerialMemoryBudget::new(Some(16 * 1024 * 1024));
    let stop = CancellationSource::new();
    let host = SerialRequest::from_memory(budget.clone(), stop.token(), None);
    let request = ExecutionRequest::serial(&host);
    let artifact = owned_artifact(&source, &request);
    let admitted = artifact.readmitted_body(&request).unwrap();
    let shared = SharedCanonicalCommitEnvelope::from_arc(admitted.canonical_arc().clone());
    drop(admitted);
    drop(artifact);
    let clone = shared.clone();
    assert!(std::ptr::eq(shared.as_ref(), clone.as_ref()));
    let held = budget.charged_memory_bytes();
    assert!(held > fixed_allocation_bill());
    drop(shared);
    assert_eq!(budget.charged_memory_bytes(), held);
    assert_eq!(clone.commit.commit_id, source.commit_id());
    drop(clone);
    assert_eq!(budget.charged_memory_bytes(), 0);
}

#[test]
fn actual_weak_position_retains_only_the_fixed_original_control_bill_until_last_drop() {
    let source = source_artifact();
    let budget = SerialMemoryBudget::new(Some(16 * 1024 * 1024));
    let stop = CancellationSource::new();
    let host = SerialRequest::from_memory(budget.clone(), stop.token(), None);
    let request = ExecutionRequest::serial(&host);
    let artifact = owned_artifact(&source, &request);
    let positioned = artifact.readmitted_body(&request).unwrap();
    let retained = branch::runtime::state::subsystems::history::canonical_publication_routes::retained_position::RetainedCanonicalPosition::from_positioned(&positioned);
    let same = retained.clone();
    let fixed = fixed_allocation_bill();
    drop(artifact);
    assert!(budget.charged_memory_bytes() > fixed);
    drop(positioned);
    assert!(retained.resident().is_none());
    assert_eq!(
        budget.charged_memory_bytes(),
        fixed,
        "payload heaps and original raw bytes are gone"
    );
    drop(retained);
    assert_eq!(
        budget.charged_memory_bytes(),
        fixed,
        "the remaining actual Weak owner shares one bill"
    );
    drop(same);
    assert_eq!(budget.charged_memory_bytes(), 0);
}

fn owned_artifact(source: &Frame, request: &ExecutionRequest<'_, '_>) -> Frame {
    let mut bytes =
        ExecutionRequestArrayBuilder::<u8>::allocate(*request, source.as_bytes().len()).unwrap();
    bytes.extend_from_slice(source.as_bytes()).unwrap();
    Frame::from_owned_bytes(bytes.seal().unwrap().into_immutable_bytes()).unwrap()
}

fn canonical_source() -> CanonicalCommitEnvelope {
    let id = EntityId::new(PartitionId::main(), 1, 1);
    envelope_with_patch_and_update(RecordRef::Entity(id), id)
}

fn source_artifact() -> Frame {
    let host = worth_harness::facade::execution_fixture::serial_request();
    let request = ExecutionRequest::serial(&host);
    let envelope = canonical_source();
    assert!((*envelope.control_allocation_for_test()).is_none());
    let positioned =
        readmit_positioned_canonical_commit(PatchStreamPosition(1), Arc::new(envelope)).unwrap();
    encode_canonical_frame_for_request(&positioned, &request).unwrap()
}

fn fixed_allocation_bill() -> u64 {
    // Independent oracle over the concrete allocated types, not the production
    // quote helper: a zero/omitted control reservation must fail this proof.
    fn bytes<T>() -> usize {
        std::alloc::Layout::new::<(usize, usize)>()
            .extend(std::alloc::Layout::new::<T>())
            .unwrap()
            .0
            .pad_to_align()
            .size()
    }
    let bytes =
        bytes::<branch::history::data::canonical_commit_envelope::CanonicalCommitEnvelope>()
            .checked_add(bytes::<CanonicalEnvelopeControlAllocation>())
            .unwrap();
    assert!(bytes > 0);
    u64::try_from(bytes).unwrap()
}

#[test]
fn embedded_checkpoint_preserves_ignored_unknown_nested_fields_without_retaining_their_heaps() {
    use branch::history::data::EmbeddedCheckpointEnvelopeRef;
    #[derive(serde::Serialize)]
    struct Extended<'a, T> {
        #[serde(flatten)]
        original: EmbeddedCheckpointEnvelopeRef<'a>,
        #[serde(rename = "future \" \\ λ")]
        future: &'a T,
    }
    let original = canonical_source();
    let original = &original;
    assert!(original.derived_index_artifacts.is_empty());
    // Fixture input uses the canonical owner's wire projection; no copied
    // canonical projector or JSON conversion of its u128 values participates.
    let known = rmp_serde::to_vec_named(&EmbeddedCheckpointEnvelopeRef::new(original)).unwrap();
    let future = serde_json::json!({"escaped \" \\ λ": ["line\n\u{0000}雪".repeat(1024), {"inner": [true, null, 7]}]});
    let extended = rmp_serde::to_vec_named(&Extended {
        original: EmbeddedCheckpointEnvelopeRef::new(original),
        future: &future,
    })
    .unwrap();
    let budget = SerialMemoryBudget::new(Some(16 * 1024 * 1024));
    let stop = CancellationSource::new();
    let host = SerialRequest::from_memory(budget.clone(), stop.token(), None);
    let request = ExecutionRequest::serial(&host);
    let baseline = readmit_checkpoint_body(&known, None, &request).unwrap();
    assert_eq!(&baseline, original);
    let held = budget.charged_memory_bytes();
    assert!(held > 0);
    drop(baseline);
    assert_eq!(budget.charged_memory_bytes(), 0);
    let check = |bytes: &[u8]| {
        let accepted = readmit_checkpoint_body(bytes, None, &request).unwrap();
        assert_eq!(&accepted, original);
        assert_eq!(
            budget.charged_memory_bytes(),
            held,
            "ignored/absent input is not retained decoded storage"
        );
        drop(accepted);
        assert_eq!(budget.charged_memory_bytes(), 0);
    };
    check(&extended);
    // Use rmp-serde's actual extension producer, not a copied envelope codec.
    #[derive(serde::Serialize)]
    #[serde(rename = "_ExtStruct")]
    struct Extension<'a>((i8, Binary<'a>));
    struct Binary<'a>(&'a [u8]);
    impl serde::Serialize for Binary<'_> {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_bytes(self.0)
        }
    }
    for (length, marker) in [
        (1, 0xd4),
        (2, 0xd5),
        (4, 0xd6),
        (8, 0xd7),
        (16, 0xd8),
        (3, 0xc7),
        (256, 0xc8),
        (65536, 0xc9),
    ] {
        let payload = vec![0x7b; length];
        let extension = Extension((-7, Binary(&payload)));
        assert_eq!(rmp_serde::to_vec_named(&extension).unwrap()[0], marker);
        let bytes = rmp_serde::to_vec_named(&Extended {
            original: EmbeddedCheckpointEnvelopeRef::new(original),
            future: &extension,
        })
        .unwrap();
        check(&bytes);
    }
    // Remove only original nil Option fields from real producer bytes. The
    // unrelated u128 tokens and every known body lane remain untouched.
    let mut omitted = known.clone();
    assert_eq!(omitted[0], 0xde, "the actual producer emits a map16");
    let mut fields = u16::from_be_bytes([omitted[1], omitted[2]]);
    for name in [
        "schema_transition",
        "caller_association",
        "required_output_origin",
        "required_output_materialization",
        "branch_cell_checkpoint",
        "strategy_artifacts",
        "schema_continuation_descriptor",
        "schema_reconciliation_descriptor",
    ] {
        let mut needle = rmp_serde::to_vec(name).unwrap();
        needle.push(0xc0);
        let matches: Vec<_> = omitted
            .windows(needle.len())
            .enumerate()
            .filter_map(|(at, bytes)| (bytes == needle).then_some(at))
            .collect();
        if name == "schema_transition" {
            assert_eq!(matches.len(), 1);
        }
        if let [at] = matches.as_slice() {
            omitted.drain(*at..*at + needle.len());
            fields -= 1;
            omitted[1..3].copy_from_slice(&fields.to_be_bytes());
            check(&omitted);
        }
    }
}

#[test]
fn frame_refuses_a_retired_merge_slot_after_wire_verification() {
    use contracts::durability::canonical_commit_artifact::{
        borrowed_payload::BorrowedPayload, frame::CanonicalCommitArtifactHeader,
        payload_digest::RelationalCanonicalCommitArtifactDigestOwnerPort as _,
        readmission_refusal::RelationalCanonicalCommitArtifactRefusal as Refusal,
    };

    let host = worth_harness::facade::execution_fixture::serial_request();
    let request = ExecutionRequest::serial(&host);
    let source = source_artifact();
    let (mut header, stored) = CanonicalCommitArtifactHeader::verify(source.as_bytes()).unwrap();
    let payload = request
        .run_native_with_checkpoint(|context| {
            super::normalized_frame::expand(&header, stored, &request, context).unwrap()
        })
        .unwrap()
        .0;
    let payload = payload.bytes();
    let body = BorrowedPayload(payload)
        .field("canonical", &request)
        .unwrap()
        .0;
    let start = payload
        .windows(body.len())
        .position(|field| field == body)
        .unwrap();
    assert_eq!(body[0], 0xde, "the current producer emits map16");
    let fields = u16::from_be_bytes([body[1], body[2]]);
    let mut payload = payload.to_vec();
    payload[start + 1..start + 3].copy_from_slice(&(fields + 1).to_be_bytes());
    let mut retired_slot = rmp_serde::to_vec("merge_execution_authority").unwrap();
    retired_slot.push(0xc0);
    payload.splice(start + 3..start + 3, retired_slot);
    use sha2::{Digest as _, Sha256};
    let leaf =
        |name| Sha256::digest(BorrowedPayload(&payload).field(name, &request).unwrap().0).into();
    header.digest = super::RelationalCanonicalCommitArtifactDigest::from_leaves(
        header.position.0,
        header.commit_id.0,
        leaf("position"),
        leaf("canonical"),
        leaf("original_inputs"),
    );
    let plan = super::value_table::Normalization::build(&[&payload], |_| Ok::<_, ()>(None))
        .ok()
        .unwrap();
    let seal = super::normalized_frame::seal(&plan, &[&payload], payload.len(), &header, |_| {
        Ok::<_, ()>(())
    })
    .unwrap();
    let mut frame = header
        .emit(super::normalized_frame::payload_len(&plan) as u64)
        .to_vec();
    super::normalized_frame::emit(&plan, &[&payload], payload.len(), &seal, |bytes| {
        frame.extend_from_slice(bytes);
        Ok::<_, ()>(())
    })
    .unwrap();
    let frame = Frame::copy_frame_original(&frame, &request)
        .unwrap_or_else(|_| panic!("the malformed body must pass framing and digest verification"));
    assert!(matches!(
        frame.readmitted_body(&request),
        Err(Refusal::NonCanonicalPayload)
    ));
}

#[test]
fn durable_and_memory_frames_splice_the_committed_fields_into_reference_bytes() {
    let budget = SerialMemoryBudget::new(Some(16 * 1024 * 1024));
    let stop = CancellationSource::new();
    let host = SerialRequest::from_memory(budget.clone(), stop.token(), None);
    let request = ExecutionRequest::serial(&host);
    // Four positions cover one-, three-, five- and nine-byte MessagePack integers.
    for position in [
        PatchStreamPosition(1),
        PatchStreamPosition(300),
        PatchStreamPosition(70_000),
        PatchStreamPosition(u64::MAX),
    ] {
        let positioned =
            readmit_positioned_canonical_commit(position, Arc::new(canonical_source())).unwrap();
        let reference = encode_canonical_frame_for_request(&positioned, &request).unwrap();
        let original = RelationalOriginalRootCommitEvidence::prepare(
            &request,
            Arc::clone(positioned.canonical_arc()),
        )
        .unwrap();
        let before_preparation = budget.charged_memory_bytes();
        let prepared = PreparedOriginalCanonicalPayload::capture(
            &original,
            Arc::clone(positioned.canonical_arc()),
            &request,
        )
        .unwrap();
        assert!(budget.charged_memory_bytes() > 0);
        let durable = encode_prepared_frame_for_request(position, &prepared, &request).unwrap();
        assert_eq!(durable.as_bytes(), reference.as_bytes());
        let memory = RelationalCanonicalCommitArtifact::from_memory_publication(
            position, &prepared, &request,
        )
        .unwrap();
        assert_eq!(memory.as_bytes(), reference.as_bytes());
        drop((memory, durable, prepared));
        // The envelope and its shared schema remain live after the prepared
        // artifact is discarded. They must hold none of its funding.
        assert_eq!(budget.charged_memory_bytes(), before_preparation);
        drop((original, reference, positioned));
        assert_eq!(budget.charged_memory_bytes(), 0);
    }
}

#[test]
fn prepared_payload_capture_refuses_cancelled_request_and_releases_memory() {
    let budget = SerialMemoryBudget::new(Some(16 * 1024 * 1024));
    let envelope = Arc::new(canonical_source());
    let live = CancellationSource::new();
    let live_host = SerialRequest::from_memory(budget.clone(), live.token(), None);
    let original = RelationalOriginalRootCommitEvidence::prepare(
        &ExecutionRequest::serial(&live_host),
        Arc::clone(&envelope),
    )
    .unwrap();
    let held = budget.charged_memory_bytes();
    let stop = CancellationSource::new();
    stop.cancel();
    let host = SerialRequest::from_memory(budget.clone(), stop.token(), None);
    let request = ExecutionRequest::serial(&host);
    let outcome = PreparedOriginalCanonicalPayload::capture(&original, envelope, &request);
    assert!(outcome.is_err());
    assert_eq!(budget.charged_memory_bytes(), held);
    drop(original);
    assert_eq!(budget.charged_memory_bytes(), 0);
}

#[test]
fn prepared_payload_capture_refuses_evidence_for_a_foreign_envelope() {
    // Equal DATA in a distinct allocation is still another envelope: the
    // spliced bytes must come from evidence prepared for this exact owner.
    let budget = SerialMemoryBudget::new(Some(16 * 1024 * 1024));
    let stop = CancellationSource::new();
    let host = SerialRequest::from_memory(budget.clone(), stop.token(), None);
    let request = ExecutionRequest::serial(&host);
    let owner = Arc::new(canonical_source());
    let foreign = Arc::new(canonical_source());
    let original =
        RelationalOriginalRootCommitEvidence::prepare(&request, Arc::clone(&owner)).unwrap();
    let refused = PreparedOriginalCanonicalPayload::capture(&original, foreign, &request);
    assert!(matches!(
        refused,
        Err(RelationalRecoveryStop::Durability(ref error))
            if error.detail == "prepared root evidence does not own the publication envelope"
    ));
    assert!(PreparedOriginalCanonicalPayload::capture(&original, owner, &request).is_ok());
}
