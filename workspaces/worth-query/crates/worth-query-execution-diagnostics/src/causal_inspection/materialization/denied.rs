use super::super::admission_decision::CausalInspectionAdmissionSubject;
use super::super::identity::CausalInspectionOutcomeIdentity;
use super::*;
use crate::evidence_identity::WorthQueryEvidenceIdentityDerivationDenial;
use crate::evidence_identity::WorthQueryEvidenceScope;

pub fn materialize_denied_causal_inspection(
    inspection: &DeniedCausalInspection,
    bridge_denial: Option<&BridgeCausalEnvelopeDenial>,
    redaction_policy: CausalInspectionRedactionPolicy,
    materialization_policy: CausalInspectionMaterializationPolicy,
) -> Result<QueryCausalInspectionArtifact, WorthQueryEvidenceIdentityDerivationDenial> {
    let denial_reason = inspection
        .decision()
        .violation_kind()
        .map_or("bridge_envelope_denial".to_string(), |kind| {
            kind.as_str().to_string()
        });
    materialize_denial(
        inspection.subject(),
        inspection.denied_inspection_identity(),
        denial_reason,
        DenialSource::Query(bridge_denial),
        redaction_policy,
        materialization_policy,
    )
}

impl super::BridgeBackedInspection<'_> {
    pub(in crate::causal_inspection) fn materialize_denial(
        self,
        bridge_denial: &BridgeCausalEnvelopeDenial,
        redaction_policy: CausalInspectionRedactionPolicy,
        materialization_policy: CausalInspectionMaterializationPolicy,
    ) -> Result<QueryCausalInspectionArtifact, WorthQueryEvidenceIdentityDerivationDenial> {
        materialize_denial(
            self.subject(),
            self.identity(),
            "bridge_envelope_denial".to_owned(),
            DenialSource::Bridge(bridge_denial),
            redaction_policy,
            materialization_policy,
        )
    }
}

enum DenialSource<'a> {
    Query(Option<&'a BridgeCausalEnvelopeDenial>),
    Bridge(&'a BridgeCausalEnvelopeDenial),
}

fn materialize_denial(
    subject: &CausalInspectionAdmissionSubject,
    identity: &CausalInspectionOutcomeIdentity,
    denial_reason: String,
    source: DenialSource<'_>,
    redaction_policy: CausalInspectionRedactionPolicy,
    materialization_policy: CausalInspectionMaterializationPolicy,
) -> Result<QueryCausalInspectionArtifact, WorthQueryEvidenceIdentityDerivationDenial> {
    let bridge_denial = match source {
        DenialSource::Query(cause) => cause,
        DenialSource::Bridge(cause) => Some(cause),
    };
    let performance = bridge_denial.map_or_else(
        CausalInspectionPerformanceEnvelope::for_denied_query,
        CausalInspectionPerformanceEnvelope::for_bridge_denial,
    )?;
    let bridge_denial_identity = bridge_denial
        .map(compose_bridge_causal_denial_identity)
        .transpose()?;
    let bridge_denial_kind = bridge_denial.map(BridgeCausalEnvelopeDenial::kind);
    let bridge_denial_family = bridge_denial.map(BridgeCausalEnvelopeDenial::family);
    let observation = subject.query_observation_evidence_identity();
    let result_shape = subject.result_shape_context_identity().evidence_identity();
    let detail_identity = match source {
        DenialSource::Query(_) => compose_causal_denied_artifact_detail_identity(
            observation,
            result_shape,
            &denial_reason,
            bridge_denial_identity.as_ref(),
            bridge_denial_kind,
            bridge_denial_family,
        )?
        .evidence_identity()
        .clone(),
        DenialSource::Bridge(cause) => bridge_detail_identity(
            observation,
            result_shape,
            &denial_reason,
            cause,
            bridge_denial_identity
                .as_ref()
                .expect("Bridge denial identity was composed"),
        )?,
    };
    let receipt = CausalMaterializationReceipt::new(
        identity,
        None,
        None,
        redaction_policy,
        materialization_policy,
        &performance,
        &detail_identity,
    )?;
    let artifact_identity = artifact_identity(
        CausalInspectionArtifactKind::Denied,
        identity,
        None,
        None,
        &receipt,
        None,
        &detail_identity,
    )?;
    let temporal_async_explanation = QueryCausalTemporalAsyncExplanation::project(
        subject.inspection_reason(),
        subject.observation_outcome(),
        subject.resolved_evidence_families(),
        bridge_denial_family,
    )?;
    Ok(QueryCausalInspectionArtifact::Denied(
        DeniedQueryCausalInspectionArtifact::from_parts(
            identity,
            denial_reason,
            subject.query_observation_identity(),
            subject.result_shape_context_identity(),
            bridge_denial_identity,
            bridge_denial_kind,
            bridge_denial_family,
            temporal_async_explanation,
            policy::boundary_categories(),
            performance,
            receipt,
            artifact_identity,
        )?,
    ))
}

fn bridge_detail_identity(
    observation: &WorthQueryEvidenceIdentity,
    result_shape: &WorthQueryEvidenceIdentity,
    reason: &str,
    cause: &BridgeCausalEnvelopeDenial,
    identity: &WorthQueryEvidenceIdentity,
) -> Result<WorthQueryEvidenceIdentity, WorthQueryEvidenceIdentityDerivationDenial> {
    WorthQueryEvidenceIdentity::compose(
        WorthQueryEvidenceScope::CausalInspectionDeniedArtifactDetail,
    )
    .field_evidence_identity(WorthQueryEvidenceTag::new("query_observation"), observation)
    .field_evidence_identity(WorthQueryEvidenceTag::new("result_shape"), result_shape)
    .field_shape(WorthQueryEvidenceTag::new("reason"), reason)
    .field_evidence_identity(WorthQueryEvidenceTag::new("bridge_denial"), identity)
    .field_shape(
        WorthQueryEvidenceTag::new("bridge_denial_kind"),
        cause.kind().as_str(),
    )
    .field_shape(
        WorthQueryEvidenceTag::new("bridge_denial_family"),
        cause.family().as_str(),
    )
    .seal()
}
