//! The single v4 tuple projection of complete Original owner truth.
use super::{CanonicalCommitEnvelope, CanonicalCommitEnvelopeBody};
pub mod field_splice;
use field_splice::{PayloadField as F, PayloadFieldSpans, SpanRecorder};

const ORIGINAL_ROOT_PAYLOAD_DOMAIN: &str = "worth.relational.original-root.v4";

impl CanonicalCommitEnvelope {
    pub(crate) fn encode_authoritative_payload(&self) -> Result<Vec<u8>, rmp_serde::encode::Error> {
        let mut bytes = Vec::new();
        self.write_authoritative_payload(&mut bytes)?;
        Ok(bytes)
    }

    /// Emit the same complete tuple used by Original root ownership and visibility,
    /// returning where each value the artifact map shares landed.
    /// Carried schema identity is ordinary; transitions additionally retain material.
    pub(crate) fn write_authoritative_payload<W: std::io::Write + ?Sized>(
        &self,
        writer: &mut W,
    ) -> Result<PayloadFieldSpans, rmp_serde::encode::Error> {
        let CanonicalCommitEnvelopeBody {
            content,
            index_definition_delta,
            caller_association,
            required_output_codec_retirements,
            required_output_origin,
            producer_cascade_retirement,
            authored_cascade_retirement,
            authored_cascade_restoration,
            coupled_authored_publication,
            historical_output_selection,
            required_output_materialization,
            authored_index_writes,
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
            derived_index_artifacts: _,
            schema_transition,
            schema_continuation_descriptor,
            schema_reconciliation_descriptor,
            descriptor_semantics_version,
        } = &self.body;
        let mut out = SpanRecorder::new(writer);
        // Cancelled evidence is appended only when present, so every envelope
        // without a cancelled slot keeps its exact payload and digest.
        out.tuple(6 + usize::from(!cancelled_record_allocations.is_empty()))?;
        out.owned(ORIGINAL_ROOT_PAYLOAD_DOMAIN)?;
        out.tuple(10)?;
        out.shared(F::Commit, commit)?;
        out.shared(F::BranchContext, branch_context)?;
        out.shared(F::BranchCellCheckpoint, branch_cell_checkpoint)?;
        out.shared(F::AuthorityKind, authority_kind)?;
        // Preserve the v4 commitment terms for old ordinary roots.
        out.owned(&Option::<()>::None)?;
        out.owned(&Option::<()>::None)?;
        out.owned(&[(); 0])?;
        out.owned(&[(); 0])?;
        out.shared(F::IndexDefinitionDelta, index_definition_delta)?;
        out.shared(F::CallerAssociation, caller_association)?;
        out.tuple(9)?;
        out.shared(
            F::RequiredOutputCodecRetirements,
            required_output_codec_retirements,
        )?;
        out.shared(F::RequiredOutputOrigin, required_output_origin)?;
        out.shared(F::ProducerCascadeRetirement, producer_cascade_retirement)?;
        out.shared(F::AuthoredCascadeRetirement, authored_cascade_retirement)?;
        out.shared(F::AuthoredCascadeRestoration, authored_cascade_restoration)?;
        out.shared(F::CoupledAuthoredPublication, coupled_authored_publication)?;
        out.shared(F::HistoricalOutputSelection, historical_output_selection)?;
        out.shared(
            F::RequiredOutputMaterialization,
            required_output_materialization,
        )?;
        out.shared(F::AuthoredIndexWrites, authored_index_writes)?;
        out.tuple(6)?;
        out.shared(F::SchemaVersion, schema_version)?;
        out.owned(&(
            worth_foundational_identities::facade::CanonicalDigestId::new(
                schema_authority.digest(),
            ),
            schema_transition.as_ref().map(|_| schema_authority),
        ))?;
        out.shared(F::SchemaTransition, schema_transition)?;
        out.shared(
            F::SchemaContinuationDescriptor,
            schema_continuation_descriptor,
        )?;
        out.shared(
            F::SchemaReconciliationDescriptor,
            schema_reconciliation_descriptor,
        )?;
        out.shared(F::DescriptorSemanticsVersion, descriptor_semantics_version)?;
        out.tuple(9)?;
        out.shared(F::Content, content)?;
        out.shared(F::MergedPlan, merged_plan)?;
        out.shared(F::SymbolTexts, symbol_texts)?;
        out.shared(F::RevisionSymbolReferences, revision_symbol_references)?;
        out.shared(F::RecordAllocations, record_allocations)?;
        out.shared(F::Patch, patch)?;
        out.shared(F::DescriptiveTouches, descriptive_touches)?;
        out.shared(F::Lineage, lineage)?;
        out.owned(&(
            diagnostics_summary.scope,
            diagnostics_summary.kind,
            diagnostics_summary.determinism,
        ))?;
        out.shared(F::SemanticResult, self.semantic_result())?;
        if !cancelled_record_allocations.is_empty() {
            out.shared(F::CancelledRecordAllocations, cancelled_record_allocations)?;
        }
        Ok(out.finish())
    }

    /// Emit the Authoritative artifact map, splicing every shared value from
    /// `payload`, this envelope's own tuple whose spans its writer recorded.
    pub(crate) fn write_authoritative_artifact_spliced<W: std::io::Write + ?Sized>(
        &self,
        payload: &[u8],
        spans: &PayloadFieldSpans,
        writer: &mut W,
    ) -> Result<(), rmp_serde::encode::Error> {
        let mut sink = field_splice::WireSplice {
            payload,
            spans,
            out: writer,
        };
        sink.map(super::wire_projection::field_count(&self.body))?;
        super::wire_projection::visit_fields(
            self,
            super::wire_projection::EnvelopeProjection::Authoritative,
            &mut sink,
        )
    }
}

#[path = "payload_encoding_tests.rs"]
pub mod tests;

/// Receiver-scoped fixtures for the Relational unit courts.
#[doc(hidden)]
pub trait CanonicalCommitEnvelopeFixturePort: Sized {
    fn encode_authoritative_payload_for_test(&self) -> Result<Vec<u8>, rmp_serde::encode::Error>;
}

impl CanonicalCommitEnvelopeFixturePort for CanonicalCommitEnvelope {
    fn encode_authoritative_payload_for_test(&self) -> Result<Vec<u8>, rmp_serde::encode::Error> {
        self.encode_authoritative_payload()
    }
}
