//! One exhaustive classification of complete envelope fields for each placement.
use super::payload_encoding::field_splice::{PayloadField as F, StructSink, WireFieldSink};
use super::{CanonicalCommitEnvelope, CanonicalCommitEnvelopeBody};
use crate::diagnostics::data::RelationalDiagnosticArtifact;
use crate::indexes::data::DerivedIndexArtifacts;
use serde::ser::SerializeStruct;

#[derive(Clone, Copy)]
pub enum EnvelopeProjection {
    Full,
    Authoritative,
    Checkpoint,
}
pub(super) fn serialize<S: serde::Serializer>(
    envelope: &CanonicalCommitEnvelope,
    serializer: S,
    projection: EnvelopeProjection,
) -> Result<S::Ok, S::Error> {
    let mut fields =
        serializer.serialize_struct("CanonicalCommitEnvelope", field_count(&envelope.body))?;
    visit_fields(envelope, projection, &mut StructSink(&mut fields))?;
    fields.end()
}

/// The number of fields every projection of `body` emits.
pub(super) fn field_count(body: &CanonicalCommitEnvelopeBody) -> usize {
    29 + usize::from(!body.authored_index_writes.is_unavailable())
        + usize::from(body.producer_cascade_retirement.is_some())
        + usize::from(body.coupled_authored_publication.is_some())
        + usize::from(body.historical_output_selection.is_some())
        + usize::from(!body.cancelled_record_allocations.is_empty())
}

/// Emit every field of `projection` in wire order. Values the Original tuple
/// also carries are `shared`; the rest are produced for this projection.
pub(super) fn visit_fields<K: WireFieldSink>(
    envelope: &CanonicalCommitEnvelope,
    projection: EnvelopeProjection,
    fields: &mut K,
) -> Result<(), K::Error> {
    let CanonicalCommitEnvelopeBody {
        content,
        producer_cascade_retirement,
        authored_cascade_retirement,
        authored_cascade_restoration,
        index_definition_delta,
        caller_association,
        authored_index_writes,
        required_output_codec_retirements,
        required_output_origin,
        coupled_authored_publication,
        historical_output_selection,
        required_output_materialization,
        commit,
        branch_context,
        branch_cell_checkpoint,
        authority_kind,
        schema_version,
        schema_authority,
        merged_plan,
        symbol_texts,
        revision_symbol_references,
        record_allocations,
        cancelled_record_allocations,
        patch,
        descriptive_touches,
        diagnostics_summary,
        lineage,
        derived_index_artifacts,
        schema_transition,
        schema_continuation_descriptor,
        schema_reconciliation_descriptor,
        descriptor_semantics_version,
    } = &envelope.body;
    let omitted_diagnostics = RelationalDiagnosticArtifact {
        scope: diagnostics_summary.scope,
        kind: diagnostics_summary.kind,
        determinism: diagnostics_summary.determinism,
        entries: Vec::new(),
    };
    let omitted_indexes = DerivedIndexArtifacts::default();
    fields.shared(
        "caller_association",
        F::CallerAssociation,
        caller_association,
    )?;
    fields.shared(
        "index_definition_delta",
        F::IndexDefinitionDelta,
        index_definition_delta,
    )?;
    fields.shared(
        "semantic_result",
        F::SemanticResult,
        envelope.semantic_result(),
    )?;
    if !authored_index_writes.is_unavailable() {
        fields.shared(
            "authored_index_writes",
            F::AuthoredIndexWrites,
            authored_index_writes,
        )?;
    }
    fields.shared(
        "required_output_codec_retirements",
        F::RequiredOutputCodecRetirements,
        required_output_codec_retirements,
    )?;
    fields.shared(
        "required_output_origin",
        F::RequiredOutputOrigin,
        required_output_origin,
    )?;
    if let Some(group) = coupled_authored_publication {
        fields.shared(
            "coupled_authored_publication",
            F::CoupledAuthoredPublication,
            group,
        )?;
    }
    if let Some(selection) = historical_output_selection {
        fields.shared(
            "historical_output_selection",
            F::HistoricalOutputSelection,
            selection,
        )?;
    }
    if producer_cascade_retirement.is_some() {
        fields.shared(
            "producer_cascade_retirement",
            F::ProducerCascadeRetirement,
            producer_cascade_retirement,
        )?;
    }
    fields.shared(
        "authored_cascade_retirement",
        F::AuthoredCascadeRetirement,
        authored_cascade_retirement,
    )?;
    fields.shared(
        "authored_cascade_restoration",
        F::AuthoredCascadeRestoration,
        authored_cascade_restoration,
    )?;
    fields.shared("content", F::Content, content)?;
    fields.shared(
        "required_output_materialization",
        F::RequiredOutputMaterialization,
        required_output_materialization,
    )?;
    fields.shared("commit", F::Commit, commit)?;
    fields.shared("branch_context", F::BranchContext, branch_context)?;
    fields.shared(
        "branch_cell_checkpoint",
        F::BranchCellCheckpoint,
        branch_cell_checkpoint,
    )?;
    fields.shared("authority_kind", F::AuthorityKind, authority_kind)?;
    // Existing envelope formats reserve this slot. Ordinary artifacts keep their canonical bytes.
    fields.owned("strategy_artifacts", &Option::<()>::None)?;
    fields.shared("schema_version", F::SchemaVersion, schema_version)?;
    fields.owned("schema_authority", schema_authority)?;
    fields.shared("merged_plan", F::MergedPlan, merged_plan)?;
    fields.shared("symbol_texts", F::SymbolTexts, symbol_texts)?;
    fields.shared(
        "revision_symbol_references",
        F::RevisionSymbolReferences,
        revision_symbol_references,
    )?;
    fields.shared(
        "record_allocations",
        F::RecordAllocations,
        record_allocations,
    )?;
    if !cancelled_record_allocations.is_empty() {
        fields.shared(
            "cancelled_record_allocations",
            F::CancelledRecordAllocations,
            cancelled_record_allocations,
        )?;
    }
    fields.shared("patch", F::Patch, patch)?;
    fields.shared(
        "descriptive_touches",
        F::DescriptiveTouches,
        descriptive_touches,
    )?;
    fields.owned(
        "diagnostics_summary",
        if matches!(projection, EnvelopeProjection::Authoritative) {
            &omitted_diagnostics
        } else {
            diagnostics_summary
        },
    )?;
    fields.shared("lineage", F::Lineage, lineage)?;
    fields.owned(
        "derived_index_artifacts",
        if matches!(projection, EnvelopeProjection::Full) {
            derived_index_artifacts
        } else {
            &omitted_indexes
        },
    )?;
    fields.shared("schema_transition", F::SchemaTransition, schema_transition)?;
    fields.shared(
        "schema_continuation_descriptor",
        F::SchemaContinuationDescriptor,
        schema_continuation_descriptor,
    )?;
    fields.shared(
        "schema_reconciliation_descriptor",
        F::SchemaReconciliationDescriptor,
        schema_reconciliation_descriptor,
    )?;
    fields.shared(
        "descriptor_semantics_version",
        F::DescriptorSemanticsVersion,
        descriptor_semantics_version,
    )
}
