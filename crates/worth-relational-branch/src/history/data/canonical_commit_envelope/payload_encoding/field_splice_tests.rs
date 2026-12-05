//! The spliced artifact map is byte-identical to the serde projection, and the
//! recorded tuple is byte-identical to serializing the v4 tuple directly.
use super::super::super::{AuthoritativeArtifactEnvelopeRef, CanonicalCommitEnvelope};
use super::{PayloadField, PayloadFieldSpans};
use crate::history::data::CancelledRecordAllocation;
use crate::identity::data::{EntityId, PartitionId};
use crate::transactions::data::primitives::RecordRef;
use worth_relational_contracts::internal_port::history::data::canonical_record_allocation::RecordAllocationOrigin;

fn fixture(cancelled: bool) -> CanonicalCommitEnvelope {
    let entity = EntityId::new(PartitionId(7), 3, 1);
    let mut envelope = super::super::super::tests::envelope_with_patch_and_update_for_test(
        RecordRef::Entity(entity),
        entity,
    );
    if cancelled {
        envelope
            .body
            .cancelled_record_allocations
            .push(CancelledRecordAllocation::new(
                RecordRef::Entity(EntityId::new(PartitionId(7), 9, 1)),
                RecordAllocationOrigin::Reclaimed {
                    prior_generation: 4,
                },
            ));
    }
    envelope
}

/// Independent oracle: the v4 tuple built as one nested Rust tuple and
/// serialized by `rmp_serde` in a single pass.
fn derived_tuple(envelope: &CanonicalCommitEnvelope) -> Vec<u8> {
    let b = &envelope.body;
    let identity = (
        &b.commit,
        &b.branch_context,
        &b.branch_cell_checkpoint,
        &b.authority_kind,
        Option::<()>::None,
        Option::<()>::None,
        [(); 0],
        [(); 0],
        &b.index_definition_delta,
        &b.caller_association,
    );
    let publications = (
        &b.required_output_codec_retirements,
        &b.required_output_origin,
        &b.producer_cascade_retirement,
        &b.authored_cascade_retirement,
        &b.authored_cascade_restoration,
        &b.coupled_authored_publication,
        &b.historical_output_selection,
        &b.required_output_materialization,
        &b.authored_index_writes,
    );
    let schema = (
        &b.schema_version,
        (
            worth_foundational_identities::facade::CanonicalDigestId::new(
                b.schema_authority.digest(),
            ),
            b.schema_transition.as_ref().map(|_| &b.schema_authority),
        ),
        &b.schema_transition,
        &b.schema_continuation_descriptor,
        &b.schema_reconciliation_descriptor,
        &b.descriptor_semantics_version,
    );
    let records = (
        &b.content,
        &b.merged_plan,
        &b.symbol_texts,
        &b.revision_symbol_references,
        &b.record_allocations,
        &b.patch,
        &b.descriptive_touches,
        &b.lineage,
        (
            b.diagnostics_summary.scope,
            b.diagnostics_summary.kind,
            b.diagnostics_summary.determinism,
        ),
    );
    let domain = "worth.relational.original-root.v4";
    let semantic = envelope.semantic_result();
    if b.cancelled_record_allocations.is_empty() {
        rmp_serde::to_vec_named(&(domain, identity, publications, schema, records, semantic))
    } else {
        rmp_serde::to_vec_named(&(
            domain,
            identity,
            publications,
            schema,
            records,
            semantic,
            &b.cancelled_record_allocations,
        ))
    }
    .unwrap()
}

fn recorded(envelope: &CanonicalCommitEnvelope) -> (Vec<u8>, PayloadFieldSpans) {
    let mut payload = Vec::new();
    let spans = envelope.write_authoritative_payload(&mut payload).unwrap();
    (payload, spans)
}

fn spliced(
    envelope: &CanonicalCommitEnvelope,
    payload: &[u8],
    spans: &PayloadFieldSpans,
) -> Vec<u8> {
    let mut artifact = Vec::new();
    envelope
        .write_authoritative_artifact_spliced(payload, spans, &mut artifact)
        .map(|()| artifact)
        .unwrap()
}

#[test]
fn recorded_tuple_and_spliced_map_match_their_single_pass_serializations() {
    for cancelled in [false, true] {
        let envelope = fixture(cancelled);
        let (payload, spans) = recorded(&envelope);
        assert_eq!(payload, derived_tuple(&envelope), "cancelled={cancelled}");
        let reference =
            rmp_serde::to_vec_named(&AuthoritativeArtifactEnvelopeRef::new(&envelope)).unwrap();
        assert_eq!(
            spliced(&envelope, &payload, &spans),
            reference,
            "cancelled={cancelled}"
        );
        // The cancelled value is recorded exactly when the tuple writes it.
        assert_eq!(
            spans
                .span(PayloadField::CancelledRecordAllocations)
                .is_some(),
            cancelled
        );
    }
}

#[test]
fn every_recorded_span_holds_exactly_its_value_encoding() {
    let envelope = fixture(true);
    let (payload, spans) = recorded(&envelope);
    let b = &envelope.body;
    let expected = [
        (PayloadField::Commit, rmp_serde::to_vec_named(&b.commit)),
        (PayloadField::Patch, rmp_serde::to_vec_named(&b.patch)),
        (PayloadField::Lineage, rmp_serde::to_vec_named(&b.lineage)),
        (
            PayloadField::MergedPlan,
            rmp_serde::to_vec_named(&b.merged_plan),
        ),
        (
            PayloadField::SemanticResult,
            rmp_serde::to_vec_named(envelope.semantic_result()),
        ),
        (
            PayloadField::CancelledRecordAllocations,
            rmp_serde::to_vec_named(&b.cancelled_record_allocations),
        ),
    ];
    for (field, bytes) in expected {
        assert_eq!(
            &payload[spans.span(field).unwrap()],
            bytes.unwrap().as_slice(),
            "{field:?}"
        );
    }
}

#[test]
fn a_misplaced_or_missing_span_cannot_reproduce_the_reference_map() {
    let envelope = fixture(false);
    let (payload, spans) = recorded(&envelope);
    let reference =
        rmp_serde::to_vec_named(&AuthoritativeArtifactEnvelopeRef::new(&envelope)).unwrap();
    // Mutant: splice the merged plan's bytes where the patch belongs.
    let mut swapped = spans;
    swapped.0[PayloadField::Patch as usize] = spans.0[PayloadField::MergedPlan as usize];
    assert_ne!(spliced(&envelope, &payload, &swapped), reference);
    // A span the map needs but the tuple never recorded refuses, never guesses.
    let mut missing = spans;
    missing.0[PayloadField::Patch as usize] = None;
    let mut out = Vec::new();
    assert!(envelope
        .write_authoritative_artifact_spliced(&payload, &missing, &mut out)
        .is_err());
    // A span past the payload refuses rather than reading other bytes.
    let truncated = &payload[..spans.span(PayloadField::Patch).unwrap().start];
    assert!(envelope
        .write_authoritative_artifact_spliced(truncated, &spans, &mut Vec::new())
        .is_err());
}

/// Replays `specs/lean/payload_field_splice/PayloadFieldSplice.lean`'s
/// `vector_payload`, `vector_spans`, `vector_map` and the neighbour-span
/// mutant on the compiled recorder and splice writer.
#[test]
fn field_splice_matches_lean_conformance_vectors() {
    use super::{SpanRecorder, WireFieldSink as _, WireSplice};
    let mut payload = Vec::new();
    let mut recorder = SpanRecorder::new(&mut payload);
    recorder.tuple(3).unwrap();
    recorder.owned("d").unwrap();
    recorder.shared(PayloadField::Commit, &5_u8).unwrap();
    recorder.shared(PayloadField::Patch, "ab").unwrap();
    let spans = recorder.finish();
    assert_eq!(payload, [147, 161, 100, 5, 162, 97, 98]);
    assert_eq!(spans.span(PayloadField::Commit), Some(3..4));
    assert_eq!(spans.span(PayloadField::Patch), Some(4..7));

    let map = |spans: &PayloadFieldSpans| {
        let mut out = Vec::new();
        let mut sink = WireSplice {
            payload: &payload,
            spans,
            out: &mut out,
        };
        sink.map(3).unwrap();
        sink.shared("x", PayloadField::Commit, &()).unwrap();
        sink.owned("y", &7_u8).unwrap();
        sink.shared("z", PayloadField::Patch, &()).unwrap();
        out
    };
    let expected = [131, 161, 120, 5, 161, 121, 7, 161, 122, 162, 97, 98];
    assert_eq!(map(&spans), expected);
    let mut neighbour = spans;
    neighbour.0[PayloadField::Patch as usize] = spans.0[PayloadField::Commit as usize];
    assert_ne!(map(&neighbour), expected);
}

#[test]
#[cfg(target_pointer_width = "64")]
fn original_span_records_values_beyond_the_four_gibibyte_offset() {
    let mut output = std::io::sink();
    let mut recorder = super::SpanRecorder::new(&mut output);
    // Advance the counter without materializing the preceding bytes. The
    // serializer emits the small value through the real counted writer.
    let offset = usize::try_from(u64::from(u32::MAX) + 1).unwrap();
    recorder.out.position = offset;
    recorder.shared(PayloadField::Patch, &42_u8).unwrap();
    assert_eq!(
        recorder.finish().span(PayloadField::Patch),
        Some(offset..offset + 1),
    );
}
