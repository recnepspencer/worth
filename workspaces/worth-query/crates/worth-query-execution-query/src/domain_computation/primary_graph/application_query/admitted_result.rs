use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryAuthenticationAdapterIdentity,
    WorthQueryPrincipalAttribute, WorthQueryRequestScope,
};
use worth_query_installation::facade::{
    ApplicationSchemaBindingIdentity, WorthQueryExternalPrincipalIdentity,
};

use super::WorthQueryApplicationQueryAccessReceipt;

pub struct WorthQueryApplicationQueryRequestAffinity {
    principal: WorthQueryExternalPrincipalIdentity,
    adapter: WorthQueryAuthenticationAdapterIdentity,
    binding: ApplicationSchemaBindingIdentity,
    attributes: Vec<WorthQueryPrincipalAttribute>,
    valid_until: std::time::Instant,
    request_scope: WorthQueryRequestScope,
}

impl WorthQueryApplicationQueryRequestAffinity {
    pub fn new<Schema, Principal, PrincipalIdentity>(
        principal: &super::super::WorthQueryAuthenticatedPrincipal<
            Schema,
            Principal,
            PrincipalIdentity,
        >,
        request_scope: &WorthQueryRequestScope,
    ) -> Self {
        Self {
            principal: principal.external_identity().clone(),
            adapter: principal.adapter_identity().clone(),
            binding: principal.binding_identity().clone(),
            attributes: principal.attributes().to_vec(),
            valid_until: principal.valid_until(),
            request_scope: request_scope.clone(),
        }
    }

    pub fn admits<Schema>(
        &self,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request_scope: &WorthQueryRequestScope,
    ) -> bool {
        principal.identity() == &self.principal
            && principal.adapter_identity() == &self.adapter
            && principal.binding_identity() == &self.binding
            && principal.attributes() == self.attributes.as_slice()
            && principal.valid_until() == self.valid_until
            && !principal.is_expired()
            && self.request_scope.same_request(request_scope)
            && request_scope.interruption().is_none()
    }
}

/// Query-admitted consumer shape. Construction is private to completed query
/// lanes, after governed projection has replaced every protected slot with a
/// typed disclosed-or-omitted value.
///
/// A consumer holding a terminal receipt still cannot construct an admitted
/// result and bypass governed projection:
pub struct WorthQueryAdmittedDisclosedApplicationResult<Query, QueryResult> {
    rows: Vec<QueryResult>,
    observed_sources: Vec<super::WorthQueryObservedSource<Query>>,
    result_set_observation: Option<super::WorthQueryObservedResultSet<Query>>,
    request_affinity: Option<WorthQueryApplicationQueryRequestAffinity>,
    receipt: WorthQueryApplicationQueryAccessReceipt,
    window_progress: Option<super::root_window::WorthQueryApplicationRootWindowProgress>,
    row_projected_bytes: Vec<usize>,
}

/// Linear proof that one governed application query completed disclosure.
///
/// Demand progression consumes this proof before observing shared state, so a
/// descriptive source receipt cannot stand in for a fresh disclosed read.
pub struct WorthQueryApplicationOutputDemandDisclosure<Query> {
    observed_sources: Vec<super::WorthQueryObservedSource<Query>>,
    result_set_observation: Option<super::WorthQueryObservedResultSet<Query>>,
    request_affinity: Option<WorthQueryApplicationQueryRequestAffinity>,
    receipt: WorthQueryApplicationQueryAccessReceipt,
}

/// Owner-issued pairing of disclosed projection values with their exact source
/// evidence. Consumers can inspect values but cannot substitute them before
/// required-output admission.
pub struct WorthQueryApplicationOutputDemandSource<Query, QueryResult> {
    rows: Vec<QueryResult>,
    disclosure: WorthQueryApplicationOutputDemandDisclosure<Query>,
    window_progress: Option<super::root_window::WorthQueryApplicationRootWindowProgress>,
    row_projected_bytes: Vec<usize>,
}

impl<Query, QueryResult> WorthQueryAdmittedDisclosedApplicationResult<Query, QueryResult> {
    pub(crate) fn new(
        rows: Vec<QueryResult>,
        receipt: WorthQueryApplicationQueryAccessReceipt,
    ) -> Self {
        Self {
            rows,
            observed_sources: Vec::new(),
            result_set_observation: None,
            request_affinity: None,
            receipt,
            window_progress: None,
            row_projected_bytes: Vec::new(),
        }
    }

    pub(crate) fn new_with_sources(
        rows: Vec<QueryResult>,
        observed_sources: Vec<super::WorthQueryObservedSource<Query>>,
        result_set_observation: super::WorthQueryObservedResultSet<Query>,
        request_affinity: WorthQueryApplicationQueryRequestAffinity,
        receipt: WorthQueryApplicationQueryAccessReceipt,
        window_progress: Option<super::root_window::WorthQueryApplicationRootWindowProgress>,
        row_projected_bytes: Vec<usize>,
    ) -> Self {
        if receipt.is_row_disclosed() {
            return Self {
                rows,
                observed_sources: Vec::new(),
                result_set_observation: None,
                request_affinity: None,
                receipt,
                window_progress,
                row_projected_bytes,
            };
        }
        Self {
            rows,
            observed_sources,
            result_set_observation: Some(result_set_observation),
            request_affinity: Some(request_affinity),
            receipt,
            window_progress,
            row_projected_bytes,
        }
    }

    /// Inspect the complete component slot already disclosed by this result.
    pub fn components<Schema, Slot, Set, Entity>(
        &self,
        reference: worth_query_declaration::facade::application_query::ApplicationQueryComponentRef<
            Schema,
            Query,
            Slot,
            Set,
            Entity,
        >,
    ) -> Option<super::WorthQueryApplicationQueryComponents<'_, Schema, Set, QueryResult>> {
        super::component_result::inspect(
            &self.rows,
            self.result_set_observation.as_ref()?,
            reference,
        )
    }

    /// Inspect the exact whole-orbit slot already disclosed by this result.
    pub fn orbit<Schema, Slot, Relation, Entity>(
        &self,
        reference: worth_query_declaration::facade::application_query::ApplicationQueryOrbitRef<
            Schema,
            Query,
            Slot,
            Relation,
            Entity,
        >,
    ) -> Option<super::WorthQueryApplicationQueryOrbit<'_, Schema, Relation, QueryResult>> {
        super::orbit_result::inspect(&self.rows, self.result_set_observation.as_ref()?, reference)
    }

    pub fn rows(&self) -> &[QueryResult] {
        &self.rows
    }

    pub fn result_set_observation(&self) -> Option<&super::WorthQueryObservedResultSet<Query>> {
        self.result_set_observation.as_ref()
    }

    pub const fn receipt(&self) -> &WorthQueryApplicationQueryAccessReceipt {
        &self.receipt
    }

    /// Consumes the governed result at a downstream publication boundary.
    /// The receipt remains execution-owned and must be projected before drop.
    pub(crate) fn into_parts(
        self,
    ) -> (
        Vec<QueryResult>,
        WorthQueryApplicationOutputDemandDisclosure<Query>,
    ) {
        (
            self.rows,
            WorthQueryApplicationOutputDemandDisclosure {
                observed_sources: self.observed_sources,
                result_set_observation: self.result_set_observation,
                request_affinity: self.request_affinity,
                receipt: self.receipt,
            },
        )
    }

    pub fn into_output_demand_source(
        self,
    ) -> WorthQueryApplicationOutputDemandSource<Query, QueryResult> {
        let window_progress = self.window_progress;
        let row_projected_bytes = self.row_projected_bytes;
        let disclosure = WorthQueryApplicationOutputDemandDisclosure {
            observed_sources: self.observed_sources,
            result_set_observation: self.result_set_observation,
            request_affinity: self.request_affinity,
            receipt: self.receipt,
        };
        WorthQueryApplicationOutputDemandSource {
            rows: self.rows,
            disclosure,
            window_progress,
            row_projected_bytes,
        }
    }
}

impl<Query, QueryResult> WorthQueryApplicationOutputDemandSource<Query, QueryResult> {
    /// Retains the actual completed query's source, parameters and observation
    /// for a later freshly governed inspection. Receipt display fields cannot
    /// manufacture this carrier.
    pub fn retain_inspection_observation(
        &self,
    ) -> Option<super::super::causal_inspection::WorthQueryApplicationQueryObservation> {
        super::super::causal_inspection::WorthQueryApplicationQueryObservation::from_disclosed_source(
            self,
        )
    }

    /// Inspect the complete component slot already disclosed by this result.
    pub fn components<Schema, Slot, Set, Entity>(
        &self,
        reference: worth_query_declaration::facade::application_query::ApplicationQueryComponentRef<
            Schema,
            Query,
            Slot,
            Set,
            Entity,
        >,
    ) -> Option<super::WorthQueryApplicationQueryComponents<'_, Schema, Set, QueryResult>> {
        super::component_result::inspect(
            &self.rows,
            self.disclosure.result_set_observation.as_ref()?,
            reference,
        )
    }

    /// Inspect the exact whole-orbit slot already disclosed by this result.
    pub fn orbit<Schema, Slot, Relation, Entity>(
        &self,
        reference: worth_query_declaration::facade::application_query::ApplicationQueryOrbitRef<
            Schema,
            Query,
            Slot,
            Relation,
            Entity,
        >,
    ) -> Option<super::WorthQueryApplicationQueryOrbit<'_, Schema, Relation, QueryResult>> {
        super::orbit_result::inspect(
            &self.rows,
            self.disclosure.result_set_observation.as_ref()?,
            reference,
        )
    }

    pub fn rows(&self) -> &[QueryResult] {
        &self.rows
    }

    pub fn observed_sources(&self) -> &[super::WorthQueryObservedSource<Query>] {
        self.disclosure.observed_sources()
    }

    pub fn result_set_observation(&self) -> Option<&super::WorthQueryObservedResultSet<Query>> {
        self.disclosure.result_set_observation.as_ref()
    }

    pub fn into_result_set_observation(self) -> Option<super::WorthQueryObservedResultSet<Query>> {
        self.disclosure.result_set_observation
    }

    pub(crate) fn into_single_source(
        self,
    ) -> Option<(QueryResult, super::WorthQueryObservedSource<Query>)> {
        let (mut sources, _, _) = self.disclosure.into_parts();
        let mut rows = self.rows.into_iter();
        let pair = (rows.next()?, sources.pop()?);
        (rows.next().is_none() && sources.is_empty()).then_some(pair)
    }

    pub(crate) fn into_parts(
        self,
    ) -> (
        Vec<QueryResult>,
        WorthQueryApplicationOutputDemandDisclosure<Query>,
    ) {
        (self.rows, self.disclosure)
    }

    pub fn receipt(&self) -> &WorthQueryApplicationQueryAccessReceipt {
        &self.disclosure.receipt
    }

    pub fn into_disclosure(self) -> WorthQueryApplicationOutputDemandDisclosure<Query> {
        self.disclosure
    }

    pub fn into_rows(self) -> Vec<QueryResult> {
        self.rows
    }

    /// Consumes a completed root-window query read into an owner-sealed page
    /// pairing the exact projected rows, progress receipt, and measured row
    /// byte sizes minted by that single execution.
    pub fn into_root_window_page(
        self,
    ) -> Option<super::root_window::WorthQueryApplicationRootWindowPage<QueryResult>> {
        let progress = self.window_progress?;
        if self.rows.len() != progress.returned_rows()
            || self.rows.len() != self.row_projected_bytes.len()
        {
            return None;
        }
        Some(
            super::root_window::WorthQueryApplicationRootWindowPage::from_executed(
                self.rows,
                progress,
                self.row_projected_bytes,
            ),
        )
    }
}

impl<Query> WorthQueryApplicationOutputDemandDisclosure<Query> {
    pub(crate) fn into_parts(
        self,
    ) -> (
        Vec<super::WorthQueryObservedSource<Query>>,
        Option<WorthQueryApplicationQueryRequestAffinity>,
        WorthQueryApplicationQueryAccessReceipt,
    ) {
        (self.observed_sources, self.request_affinity, self.receipt)
    }

    pub fn observed_sources(&self) -> &[super::WorthQueryObservedSource<Query>] {
        &self.observed_sources
    }
}

mod court_doors_for_test;
