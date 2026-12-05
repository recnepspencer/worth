use worth_query_declaration::facade::application_query::ApplicationQueryReference;
use worth_query_declaration::facade::{
    application_query::{
        ApplicationQueryBasisSupport, ApplicationQueryDependencyEquivalence,
        ApplicationQueryDisclosureContract, ApplicationQueryLaneEligibility,
        ApplicationQueryParameterDefinition, ErasedApplicationQueryDefinition,
    },
    application_schema::ApplicationSchemaBindingIdentity,
    portable_identity::WorthQueryPortableTypeIdentity,
};

use crate::{
    application_query::{
        WorthQueryApplicationCanonicalArtifact, WorthQueryApplicationQueryCanonicalWorkPolicy,
        WorthQueryInstalledApplicationContinuationContract,
        WorthQueryInstalledApplicationLiveContract,
        WorthQueryInstalledApplicationQueryAuthorization,
        WorthQueryInstalledApplicationQueryIdentity,
        WorthQueryInstalledApplicationReadFamilyBinding, WorthQueryInstalledGraphReadContract,
    },
    authority_cryptography::{AuthoritySeal, AuthoritySealVerification},
    canonical_work::WorthQueryCanonicalWorkEvidence,
    graph_obligation::{
        WorthQueryInstalledGraphObligationInspection, WorthQueryInstalledGraphObligationSet,
    },
    installed_index::WorthQueryInstalledPackageAuthority,
};

pub(crate) struct WorthQueryCompiledApplicationQuery {
    pub(super) expression_context_schema:
        Option<worth_foundational::expression_api::ExpressionSchema>,
    pub(super) binding_identity: ApplicationSchemaBindingIdentity,
    pub(super) canonical: WorthQueryApplicationCanonicalArtifact,
    pub(super) canonical_work_policy: WorthQueryApplicationQueryCanonicalWorkPolicy,
    pub(super) installation_canonical_work: WorthQueryCanonicalWorkEvidence,
    pub(super) identity: WorthQueryInstalledApplicationQueryIdentity,
    pub(super) authority_identity: AuthoritySeal,
    /// The package key `authority_identity` is known to verify under.
    pub(super) authority_verification: AuthoritySealVerification,
    pub(super) definition: ErasedApplicationQueryDefinition,
    /// The definition name, built once at installation and shared by every
    /// observed source a completed read records; reads clone the Arc only.
    pub(super) shared_name: std::sync::Arc<String>,
    pub(super) parameter_type: WorthQueryPortableTypeIdentity,
    pub(super) result_type: WorthQueryPortableTypeIdentity,
    pub(super) read_family: WorthQueryInstalledApplicationReadFamilyBinding,
    pub(super) continuation: Option<WorthQueryInstalledApplicationContinuationContract>,
    pub(super) live: Option<WorthQueryInstalledApplicationLiveContract>,
    pub(super) authorization: WorthQueryInstalledApplicationQueryAuthorization,
    pub(super) obligations: WorthQueryInstalledGraphObligationSet,
}

impl WorthQueryCompiledApplicationQuery {
    pub(in crate::application_query) fn expression_context_schema(
        &self,
    ) -> Option<&worth_foundational::expression_api::ExpressionSchema> {
        self.expression_context_schema.as_ref()
    }
    pub(crate) fn binding_identity(&self) -> &ApplicationSchemaBindingIdentity {
        &self.binding_identity
    }

    pub(crate) fn identity(&self) -> &WorthQueryInstalledApplicationQueryIdentity {
        &self.identity
    }

    pub(crate) fn canonical_basis(&self) -> &WorthQueryApplicationCanonicalArtifact {
        &self.canonical
    }

    pub(crate) const fn canonical_work_policy(
        &self,
    ) -> WorthQueryApplicationQueryCanonicalWorkPolicy {
        self.canonical_work_policy
    }

    pub(crate) const fn installation_canonical_work(&self) -> WorthQueryCanonicalWorkEvidence {
        self.installation_canonical_work
    }

    pub(crate) fn authority_identity(&self) -> &str {
        self.authority_identity.as_str()
    }

    pub(in crate::application_query) fn definition(&self) -> &ErasedApplicationQueryDefinition {
        &self.definition
    }

    pub(crate) fn name(&self) -> &str {
        self.definition.name()
    }

    pub(crate) const fn shared_name(&self) -> &std::sync::Arc<String> {
        &self.shared_name
    }

    pub(crate) fn scope_entity(&self) -> &str {
        self.definition.scope_entity()
    }

    pub(crate) fn parameter_type(&self) -> &str {
        self.parameter_type.as_str()
    }

    pub(crate) fn result_type(&self) -> &str {
        self.result_type.as_str()
    }

    pub(crate) fn parameters(&self) -> &[ApplicationQueryParameterDefinition] {
        self.definition.parameters()
    }

    pub(crate) fn read_graph(&self) -> &WorthQueryInstalledGraphReadContract {
        self.read_family.planning_contract()
    }

    pub(crate) fn dependency_equivalence(&self) -> ApplicationQueryDependencyEquivalence {
        self.definition.dependency_equivalence()
    }

    pub(crate) const fn read_family_binding(
        &self,
    ) -> &WorthQueryInstalledApplicationReadFamilyBinding {
        &self.read_family
    }

    pub(crate) const fn continuation(
        &self,
    ) -> Option<&WorthQueryInstalledApplicationContinuationContract> {
        self.continuation.as_ref()
    }

    pub(crate) const fn live(&self) -> Option<&WorthQueryInstalledApplicationLiveContract> {
        self.live.as_ref()
    }

    pub(crate) const fn is_live_whole_result(&self) -> bool {
        self.definition.is_live_whole_result()
    }

    pub(crate) const fn live_invalidation_mode(
        &self,
    ) -> Option<
        worth_query_declaration::facade::application_query::ApplicationQueryLiveInvalidationMode,
    > {
        self.definition.live_invalidation_mode()
    }

    pub(crate) fn disclosure(&self) -> &ApplicationQueryDisclosureContract {
        self.definition.disclosure()
    }

    pub(crate) const fn authorization(&self) -> &WorthQueryInstalledApplicationQueryAuthorization {
        &self.authorization
    }

    pub(crate) const fn graph_obligations(
        &self,
    ) -> WorthQueryInstalledGraphObligationInspection<'_> {
        self.obligations.inspect()
    }

    pub(crate) const fn graph_obligation_set(&self) -> &WorthQueryInstalledGraphObligationSet {
        &self.obligations
    }

    pub(crate) fn retain_graph_obligations(&self) -> WorthQueryInstalledGraphObligationSet {
        self.obligations.clone()
    }

    pub(crate) fn basis_support(&self) -> ApplicationQueryBasisSupport {
        self.definition.basis_support()
    }

    pub(crate) fn lanes(&self) -> ApplicationQueryLaneEligibility {
        self.definition.lanes()
    }

    pub(crate) fn authority_matches(&self, package: &WorthQueryInstalledPackageAuthority) -> bool {
        self.authority_verification
            .verifies_under(&package.authority_key, || {
                super::super::authority_seal::verify_installed_query_authority_seal(
                    &self.authority_identity,
                    &package.authority_key,
                    &self.binding_identity,
                    &self.identity,
                    self.obligations.identity(),
                )
            })
    }

    pub(crate) fn matches_reference_for_test<Schema, Query, Parameters, QueryResult, Scope>(
        &self,
        reference: ApplicationQueryReference<Schema, Query, Parameters, QueryResult, Scope>,
    ) -> bool {
        self.definition.matches_reference(reference)
    }
}
