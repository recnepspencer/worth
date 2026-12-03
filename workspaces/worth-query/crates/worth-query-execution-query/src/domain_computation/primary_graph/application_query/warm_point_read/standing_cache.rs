//! Bounded map-keyed standing admission cache for eligible public one-shot
//! point reads, mirroring `proofs/lean/warm_point_read/` and
//! `specs/quint/warm_point_read/`.
//!
//! Arch Law 17 & 19 contract:
//! - Framework-owned by `WorthQueryPrimaryGraphApplicationRuntimeFields` (disposed
//!   on runtime drop; purely derived state reproducible from authority alone).
//! - Positive-only: denials are never cached (`NoNegativeCacheEntry`).
//! - Never caches governed, ReBAC, emergency-elevated (`query_approved`), or
//!   row-dependent-disclosure queries.
//! - Keyed by exact tuple `(external_identity, query_identity, params_identity,
//!   branch_id, basis_is_pinned, pinned_version)` (+ binding type identity).
//! - Every hit validates request scope, `authentication_valid_until`, and
//!   retained principal decision-fact currentness at the branch head's security
//!   snapshot before serving; any mismatch evicts the entry and falls back
//!   fail-closed to the full ordinary path.
use std::any::TypeId;
use std::sync::{Arc, Mutex, PoisonError};
use worth_foundational::facade::{
    AspectContractRevision, AspectValue, CanonicalDigestId,
};
use worth_query_admission::facade::{
    application_query::WorthQueryAdmittedApplicationQueryParameters,
    authenticated_principal::{
        WorthQueryAuthenticationAdapterIdentity, WorthQueryPrincipalAttribute,
    },
};
use worth_query_execution_attempt::facade::primary_graph::WorthQueryPrincipalFreshnessEvidence;
use worth_query_execution_lineage::facade::primary_graph::WorthQueryPrimaryPrincipalBindingLayout;
use worth_query_installation::facade::{
    ApplicationSchemaBindingIdentity, WorthQueryCanonicalWorkPhases,
    WorthQueryExternalPrincipalIdentity, WorthQueryInstalledApplicationQueryBindingObservation,
    WorthQueryInstalledApplicationQueryIdentity, WorthQueryInstalledGraphProjection,
};
use worth_relational::facade::{
    branch::RelationalBranchBasisDescriptor,
    history::BranchId,
    identity::{EntityId, KindId, RelationId, VersionId},
    indexes::DerivedIndexId,
    runtime::ProjectionAspectScope,
};

use super::super::disclosure::WorthQueryApplicationDisclosureReceipt;
use crate::basis::WorthQueryProductBranchReadIdentity;
use crate::domain_computation::primary_graph::{
    schema_layout::WorthQueryPrimaryFieldLayout, WorthQueryInstalledEntityResolutionContext,
};
use crate::domain_computation::provider_session::WorthQueryGraphReadCompletion;

const MAX_STANDING_POINT_READ_ENTRIES: usize = 64;

/// Exact map key mirroring `WarmPointRead.Types.CacheKey` + pinned basis commit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StandingPointReadKey {
    pub issuer: String,
    pub subject: String,
    pub binding_type: TypeId,
    pub query: [u8; 32],
    pub parameters: [u8; 32],
    pub branch: BranchId,
    pub basis_is_pinned: bool,
    pub pinned_version: Option<VersionId>,
}

/// Zero-allocation lookup view matching [`StandingPointReadKey`].
#[derive(Clone, Copy)]
pub struct StandingPointReadLookup<'a> {
    pub issuer: &'a str,
    pub subject: &'a str,
    pub binding_type: TypeId,
    pub query: &'a [u8; 32],
    pub parameters: &'a [u8; 32],
    pub branch: &'a BranchId,
    pub pinned_version: Option<VersionId>,
}

impl StandingPointReadKey {
    fn matches(&self, lookup: &StandingPointReadLookup<'_>) -> bool {
        self.binding_type == lookup.binding_type
            && self.query == *lookup.query
            && self.parameters == *lookup.parameters
            && self.basis_is_pinned == lookup.pinned_version.is_some()
            && self.pinned_version == lookup.pinned_version
            && &self.branch == lookup.branch
            && self.issuer == lookup.issuer
            && self.subject == lookup.subject
    }

    fn from_lookup(lookup: &StandingPointReadLookup<'_>) -> Self {
        Self {
            issuer: lookup.issuer.to_owned(),
            subject: lookup.subject.to_owned(),
            binding_type: lookup.binding_type,
            query: *lookup.query,
            parameters: *lookup.parameters,
            branch: lookup.branch.clone(),
            basis_is_pinned: lookup.pinned_version.is_some(),
            pinned_version: lookup.pinned_version,
        }
    }
}

/// Retained principal authorization decision facts validated against the branch
/// head's security snapshot (`WorthQueryRetainedAuthorizationDecisionFacts`).
#[derive(Clone)]
pub struct RetainedStandingDecisionFacts {
    pub external_identity: WorthQueryExternalPrincipalIdentity,
    pub schema_binding: ApplicationSchemaBindingIdentity,
    pub adapter_identity: WorthQueryAuthenticationAdapterIdentity,
    pub attributes: Arc<[WorthQueryPrincipalAttribute]>,
    pub principal_binding_name: Arc<str>,
    pub principal_layout: Arc<WorthQueryPrimaryPrincipalBindingLayout>,
    pub expected_external_identity: AspectValue,
    pub principal_identity_value: AspectValue,
    pub mapping_entity_id: EntityId,
    pub target_relation_id: RelationId,
    pub principal_entity_id: EntityId,
    pub freshness: WorthQueryPrincipalFreshnessEvidence,
    pub last_verified_security_version: VersionId,
    pub cached_reference_generation: u64,
    pub cached_basis_descriptor: Arc<RelationalBranchBasisDescriptor>,
    pub cached_product_selection: Arc<WorthQueryProductBranchReadIdentity>,
}

/// Pre-lowered immutable point-read plan for one eligible `ExactlyOne` public
/// point query (Arch Laws 3 & 4).
#[derive(Clone)]
pub struct PreLoweredPointReadPlan {
    pub query_identity: WorthQueryInstalledApplicationQueryIdentity,
    pub parameter_binding_identity: CanonicalDigestId,
    pub scope_entity_name: Arc<str>,
    pub scope_field_name: Arc<str>,
    pub scope_entity_kind: KindId,
    pub scope_equality_index_id: DerivedIndexId,
    pub scope_field_layout: Arc<WorthQueryPrimaryFieldLayout>,
    pub resolution_context: WorthQueryInstalledEntityResolutionContext,
    pub projection_scope: ProjectionAspectScope,
    pub projection_fields: Arc<[WorthQueryInstalledGraphProjection]>,
    pub projection_contract_revisions: Arc<[AspectContractRevision]>,
    pub query_name: Arc<str>,
    pub query_identifier: Arc<String>,
    pub branch_arc: Arc<BranchId>,
    pub branch_name_arc: Arc<str>,
    pub graph_authority_identity: Arc<str>,
    pub provider_identity: Arc<str>,
    pub canonical_work: WorthQueryCanonicalWorkPhases,
    pub template_completion: WorthQueryGraphReadCompletion,
    pub disclosure_receipt: WorthQueryApplicationDisclosureReceipt,
    pub binding_observation: Option<WorthQueryInstalledApplicationQueryBindingObservation>,
    pub admitted_parameters: WorthQueryAdmittedApplicationQueryParameters,
}

/// One admitted positive standing entry in `WarmPointReadStandingCache`.
#[derive(Clone)]
pub struct StandingPointReadEntry {
    pub facts: RetainedStandingDecisionFacts,
    pub plan: PreLoweredPointReadPlan,
}

/// Framework-owned bounded cache of standing point-read admissions.
///
/// Backed by a small bounded `Vec` (≤ 64 entries) so warm lookups compare
/// borrowed `&str`/`&BranchId` keys and return `Arc<StandingPointReadEntry>`
/// with zero heap allocations.
#[derive(Default)]
pub struct WarmPointReadStandingCache {
    entries: Mutex<Vec<(StandingPointReadKey, Arc<StandingPointReadEntry>)>>,
}

impl WarmPointReadStandingCache {
    #[expect(
        clippy::disallowed_methods,
        reason = "Rust TypeId is kept solely for exact binding admission equality inside the lookup key"
    )]
    pub fn lookup_view<'a, Binding: 'static>(
        external: &'a WorthQueryExternalPrincipalIdentity,
        query: &'a WorthQueryInstalledApplicationQueryIdentity,
        parameters: &'a CanonicalDigestId,
        branch: &'a BranchId,
        pinned_version: Option<VersionId>,
    ) -> StandingPointReadLookup<'a> {
        StandingPointReadLookup {
            issuer: external.issuer(),
            subject: external.subject(),
            binding_type: TypeId::of::<Binding>(),
            query: query.as_bytes(),
            parameters: parameters.bytes(),
            branch,
            pinned_version,
        }
    }

    pub fn lookup(
        &self,
        lookup: &StandingPointReadLookup<'_>,
    ) -> Option<Arc<StandingPointReadEntry>> {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|(key, _)| key.matches(lookup))
            .map(|(_, entry)| Arc::clone(entry))
    }

    pub fn advance_verified_security_version(
        &self,
        lookup: &StandingPointReadLookup<'_>,
        new_version: VersionId,
        new_reference_generation: u64,
        new_basis_descriptor: Arc<RelationalBranchBasisDescriptor>,
        new_product_selection: Arc<WorthQueryProductBranchReadIdentity>,
    ) {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, entry)) = entries.iter_mut().find(|(key, _)| key.matches(lookup)) {
            let mut updated = (**entry).clone();
            updated.facts.last_verified_security_version = new_version;
            updated.facts.cached_reference_generation = new_reference_generation;
            updated.facts.cached_basis_descriptor = new_basis_descriptor;
            updated.facts.cached_product_selection = new_product_selection;
            *entry = Arc::new(updated);
        }
    }

    pub fn evict(&self, lookup: &StandingPointReadLookup<'_>) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(key, _)| !key.matches(lookup));
    }

    pub fn insert(&self, lookup: &StandingPointReadLookup<'_>, entry: StandingPointReadEntry) {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let arc_entry = Arc::new(entry);
        if let Some((_, existing)) = entries.iter_mut().find(|(key, _)| key.matches(lookup)) {
            *existing = arc_entry;
            return;
        }
        if entries.len() >= MAX_STANDING_POINT_READ_ENTRIES {
            entries.remove(0);
        }
        entries.push((StandingPointReadKey::from_lookup(lookup), arc_entry));
    }
}
