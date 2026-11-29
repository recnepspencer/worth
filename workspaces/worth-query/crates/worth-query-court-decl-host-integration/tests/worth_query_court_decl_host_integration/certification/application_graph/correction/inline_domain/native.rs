//! Admitted reads certify stored bytes through the production re-encoding check.
//! Literal encodings are independent oracles; these are not raw-source observations.
use super::super::model::schema::Counter;
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_host::facade::{
    declaration::application_schema::ApplicationScalarValueBinding,
    runtime::ExecutionAllocationPolicy,
};

pub(super) struct CertifiedObservation {
    identity: WorthQueryInvariantEntityIdentity<NumericSchema, Number>,
    snapshot: WorthQueryApplicationInvariantProjectionSnapshot<NumericSchema>,
}
impl CertifiedObservation {
    pub(super) fn capture(
        application: &host::Host,
        authority: &WorthQueryApplicationInvariantProjectionAuthority<NumericSchema>,
        key: &str,
    ) -> Self {
        let scope = request_scope();
        let projected = application
            .runtime()
            .with_application_advancement(&scope, |phase| {
                authority.project(
                    &phase,
                    |reader| {
                        reader
                            .resolve_entity(select_field::<_, _, _, String, _, _>(worth_query_testkit_certification_correction::facade::certification::application_graph::correction::model::schema::NumericModel, worth_query_testkit_certification_correction::facade::certification::application_graph::correction::model::schema::Number, worth_query_testkit_certification_correction::facade::certification::application_graph::correction::model::schema::NumberFacts, "Key"), key.to_owned())
                            .unwrap()
                    },
                    ExecutionAllocationPolicy::SystemAllocation,
                )
            })
            .unwrap()
            .unwrap();
        let (identity, snapshot, _) = projected.into_parts();
        Self { identity, snapshot }
    }
    pub(super) fn primary(&self, application: &host::Host) -> AspectValue {
        let runtime = application.runtime();
        let scope = request_scope();
        let value = runtime
            .with_application_advancement(&scope, |phase| {
                let execution = phase
                    .checked_execution_request_for(runtime.product_runtime())
                    .unwrap();
                self.snapshot
                    .read_fields(&execution, |reader| {
                        reader.field(&self.identity, select_field::<_, _, _, <Primary as RecordSelection>::Value, _, _>(worth_query_testkit_certification_correction::facade::certification::application_graph::correction::model::schema::NumericModel, worth_query_testkit_certification_correction::facade::certification::application_graph::correction::model::schema::Number, worth_query_testkit_certification_correction::facade::certification::application_graph::correction::model::schema::NumberFacts, "Primary"))
                    })
                    .unwrap()
                    .unwrap()
                    .unwrap()
            })
            .unwrap();
        InlineCounterBinding::encode(&value).unwrap()
    }
    pub(super) fn revision(&self, application: &host::Host) -> u64 {
        use super::super::model::composite_definition_model::DefinitionRevision;
        let runtime = application.runtime();
        let scope = request_scope();
        runtime
            .with_application_advancement(&scope, |phase| {
                let execution = phase
                    .checked_execution_request_for(runtime.product_runtime())
                    .unwrap();
                self.snapshot
                    .read_fields(&execution, |reader| {
                        reader.field(&self.identity, select_field::<_, _, _, u64, _, _>(worth_query_testkit_certification_correction::facade::certification::application_graph::correction::model::schema::NumericModel, worth_query_testkit_certification_correction::facade::certification::application_graph::correction::model::schema::Number, worth_query_testkit_certification_correction::facade::certification::application_graph::correction::model::composite_definition_model::DefinitionRevisionFacts, "DefinitionRevision"))
                    })
                    .unwrap()
                    .unwrap()
                    .unwrap()
            })
            .unwrap()
    }
}

/// Recovered Hosts expose ordinary admitted reads, with the same binary decoder.
pub(super) fn current(application: &host::Host, key: &str) -> AspectValue {
    let scope = request_scope();
    let principal = authenticate_operator(application.installed_schema(), &scope);
    let result = application
        .runtime()
        .request(&principal, &scope)
        .query(super::super::model::query::Read {
            key: key.to_owned(),
        })
        .execute()
        .unwrap();
    assert_eq!(result.rows().len(), 1);
    InlineCounterBinding::encode(&Counter(result.rows()[0].primary)).unwrap()
}

/// Exact whole-model equality detects any effect from an admitted read.
/// Cross-runtime identity is checked by literal payloads, not rebinding metadata.
pub(super) fn stable_current(application: &host::DirHost, key: &str) -> AspectValue {
    let before = application.capture_native_checkpoint_frame();
    let value = current(application, key);
    let after = application.capture_native_checkpoint_frame();
    worth_query_testkit_document_retention::facade::directory_home::assert_native_checkpoint_fully_unchanged(
        &before, &after,
    );
    value
}

pub(super) fn assert_wire(value: &AspectValue, expected: &[u8; 9]) {
    let AspectValue::InlineBytes(bytes) = value else {
        panic!("native field must carry inline bytes: {value:?}")
    };
    assert_eq!(bytes.as_bytes(), expected);
}

/// Real Foundational phase progression; byte literals remain the separate oracle.
pub(super) fn digest(value: &AspectValue) -> [u8; 32] {
    use worth_foundational::facade::{
        canonical_basis_value_for_aspect_value, canonicalization, derive_canonical_digest,
        prepare_canonical_basis_sequence, CanonicalBasisDomain, CanonicalBasisEntry,
        CanonicalBasisEntryKind, CanonicalBasisLocus, CanonicalDigestAlgorithmId,
        CanonicalizationRuleVersion,
    };
    let sequence = prepare_canonical_basis_sequence(
        CanonicalizationRuleVersion::new("fixture.inline-counter.digest.v1").unwrap(),
        CanonicalBasisDomain::Value,
        [CanonicalBasisEntry::new(
            CanonicalBasisDomain::Value,
            CanonicalBasisLocus::Root,
            CanonicalBasisEntryKind::Value,
            canonical_basis_value_for_aspect_value(value),
        )],
    )
    .unwrap();
    let ready = canonicalization()
        .digest()
        .for_sequence(sequence, CanonicalDigestAlgorithmId::sha256())
        .unwrap();
    *derive_canonical_digest(ready).value().bytes()
}
