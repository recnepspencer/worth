//! A paired original request requires a distinct real diagnostic capability.
use super::super::result::WorthQueryComparedApplicationInspection;
use super::*;
use crate::domain_computation::{
    authorization::WorthQueryAdmittedApplicationCapabilityAccess,
    primary_graph::{
        source_disclosure::OriginalSourceInspectionDisclosure, WorthQueryApplicationCommitReceipt,
    },
};
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_operation::ApplicationSourceDisclosureBinding,
    application_query::ApplicationQueryScopeBinding,
};

/// Selects comparison of two actual originals under the same installed binding.
pub struct WorthQueryChangedInspectionRequest<'a, 'p, 'r, 'o, 'source, Schema, Binding> {
    request: WorthQueryApplicationInspectionRequest<'a, 'p, 'r, 'o, Schema, Binding>,
    before: &'o WorthQueryApplicationQueryObservation,
    source: Option<ComparisonSource<'source>>,
}

/// A receipt paired with the caller's borrowed declaration, checked only under
/// the fresh comparison admission. Both borrows constrain the candidate lifetime.
pub(in crate::domain_computation::primary_graph::causal_inspection::application_inspection) struct ComparisonSource<
    'source,
> {
    receipt: &'source WorthQueryApplicationCommitReceipt,
    verify: fn(&OriginalSourceInspectionDisclosure) -> bool,
}

impl<'source> ComparisonSource<'source> {
    pub(in crate::domain_computation::primary_graph::causal_inspection::application_inspection) fn receipt(
        &self,
    ) -> &'source WorthQueryApplicationCommitReceipt {
        self.receipt
    }

    pub(in crate::domain_computation::primary_graph::causal_inspection::application_inspection) fn matches(
        &self,
        original: &OriginalSourceInspectionDisclosure,
    ) -> bool {
        (self.verify)(original)
    }
}

fn matches_disclosure<Schema, Disclosure>(original: &OriginalSourceInspectionDisclosure) -> bool
where
    Schema: ApplicationSchema,
    Disclosure: ApplicationSourceDisclosureBinding<Schema>,
{
    use crate::equality_type_id::EqualityTypeId;
    let association = original.association();
    association.declaration().parts().identity.as_str() == Disclosure::IDENTITY
        && association.source_type() == EqualityTypeId::of::<Disclosure::Source>().into_external()
        && association.query_type()
            == EqualityTypeId::of::<
                <Disclosure::Disclosure as ApplicationQueryBinding<Schema>>::Query,
            >()
            .into_external()
}

/// Reports Changed or Unchanged without disclosing Native cells. An optional
/// source candidate must separately pass the exact performed producer joins.
pub type WorthQueryChangedReferenceOnlyInspectionRequest<'a, 'p, 'r, 'o, 'source, Schema, Binding> =
    InspectionSelection<
        WorthQueryChangedInspectionRequest<'a, 'p, 'r, 'o, 'source, Schema, Binding>,
        ReferenceOnly,
    >;

impl<'a, 'p, 'r, 'o, Schema, Binding>
    WorthQueryApplicationInspectionRequest<'a, 'p, 'r, 'o, Schema, Binding>
{
    pub fn why_changed(
        self,
        before: &'o WorthQueryApplicationQueryObservation,
    ) -> WorthQueryChangedInspectionRequest<'a, 'p, 'r, 'o, 'static, Schema, Binding> {
        WorthQueryChangedInspectionRequest {
            request: self,
            before,
            source: None,
        }
    }
}

impl<'a, 'p, 'r, 'o, 'source, Schema, Binding>
    WorthQueryChangedInspectionRequest<'a, 'p, 'r, 'o, 'source, Schema, Binding>
{
    /// Supply an original source candidate and borrow its declared disclosure
    /// binding. Fresh admission precedes checking the retained association.
    ///
    /// ```
    /// use worth_query_execution::facade::{
    ///     causal_inspection::WorthQueryChangedInspectionRequest,
    ///     primary_graph::WorthQueryApplicationCommitReceipt,
    /// };
    /// use worth_query_declaration::facade::application_operation::ApplicationSourceDisclosureBinding;
    /// use worth_query_installation::facade::ApplicationSchema;
    ///
    /// fn retain_candidate<'s, S: ApplicationSchema, B, D>(
    ///     changed: WorthQueryChangedInspectionRequest<'_, '_, '_, '_, '_, S, B>,
    ///     receipt: &'s WorthQueryApplicationCommitReceipt,
    ///     disclosure: &'s D,
    /// ) where D: ApplicationSourceDisclosureBinding<S, Disclosure = B> {
    ///     let _ = changed.caused_by(receipt, disclosure);
    /// }
    /// ```
    ///
    /// ```compile_fail,E0061
    /// use worth_query_execution::facade::{
    ///     causal_inspection::WorthQueryChangedInspectionRequest,
    ///     primary_graph::WorthQueryApplicationCommitReceipt,
    /// };
    /// use worth_query_installation::facade::ApplicationSchema;
    ///
    /// fn receipt_alone<S: ApplicationSchema, B>(
    ///     changed: WorthQueryChangedInspectionRequest<'_, '_, '_, '_, '_, S, B>,
    ///     receipt: &WorthQueryApplicationCommitReceipt,
    /// ) {
    ///     let _ = changed.caused_by(receipt);
    /// }
    /// ```
    ///
    /// ```compile_fail,E0597
    /// use worth_query_execution::facade::{
    ///     causal_inspection::WorthQueryChangedInspectionRequest,
    ///     primary_graph::WorthQueryApplicationCommitReceipt,
    /// };
    /// use worth_query_declaration::facade::application_operation::ApplicationSourceDisclosureBinding;
    /// use worth_query_installation::facade::ApplicationSchema;
    ///
    /// fn cannot_outlive_disclosure<S: ApplicationSchema, B, D>(
    ///     changed: WorthQueryChangedInspectionRequest<'_, '_, '_, '_, '_, S, B>,
    ///     receipt: &WorthQueryApplicationCommitReceipt,
    ///     declaration: D,
    /// ) where D: ApplicationSourceDisclosureBinding<S, Disclosure = B> {
    ///     let request = {
    ///         let disclosure = declaration;
    ///         changed.caused_by(receipt, &disclosure)
    ///     };
    ///     drop(request);
    /// }
    /// ```
    pub fn caused_by<'candidate, Disclosure>(
        self,
        source: &'candidate WorthQueryApplicationCommitReceipt,
        _disclosure: &'candidate Disclosure,
    ) -> WorthQueryChangedInspectionRequest<'a, 'p, 'r, 'o, 'candidate, Schema, Binding>
    where
        Schema: ApplicationSchema,
        Disclosure: ApplicationSourceDisclosureBinding<Schema, Disclosure = Binding>,
    {
        WorthQueryChangedInspectionRequest {
            request: self.request,
            before: self.before,
            source: Some(ComparisonSource {
                receipt: source,
                verify: matches_disclosure::<Schema, Disclosure>,
            }),
        }
    }

    pub fn reference_only(
        self,
    ) -> WorthQueryChangedReferenceOnlyInspectionRequest<'a, 'p, 'r, 'o, 'source, Schema, Binding>
    {
        InspectionSelection::<_, ReferenceOnly>::select(self)
    }
}

impl<'a, 'p, 'r, 'o, 'source, Schema, Binding>
    WorthQueryChangedReferenceOnlyInspectionRequest<'a, 'p, 'r, 'o, 'source, Schema, Binding>
where
    Schema: ApplicationSchema,
    Binding: ApplicationQueryBinding<Schema>,
{
    pub fn with_allocation_policy<'funding>(
        self,
        allocation_policy: ExecutionAllocationPolicy<'funding, 'funding>,
    ) -> WorthQueryChangedReferenceOnlyInspectionRequest<
        'funding,
        'p,
        'r,
        'o,
        'source,
        Schema,
        Binding,
    >
    where
        'a: 'funding,
    {
        InspectionSelection::<_, ReferenceOnly>::select(WorthQueryChangedInspectionRequest {
            request: self
                .0
                .request
                .with_allocation_policy_core(allocation_policy),
            before: self.0.before,
            source: self.0.source,
        })
    }

    /// Public inspection metadata still requires actual governed payload policy.
    /// A Public query has no diagnostic field contract and refuses this mode.
    pub fn execute_with_diagnostic<Capability, Operation, Input>(
        self,
        diagnostic: WorthQueryAdmittedApplicationCapabilityAccess<
            Schema,
            Capability,
            Operation,
            Input,
        >,
    ) -> Result<WorthQueryComparedApplicationInspection<'o>, WorthQueryApplicationInspectionDenial>
    where
        Input: ApplicationCapabilityRequest<
            Schema,
            Capability,
            Scope = <Binding::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Scope,
        >,
    {
        let runtime = self.0.request.runtime;
        let request = self.0.request.request;
        self.0.request.execute_comparison_with(
            self.0.before,
            self.0.source,
            |execution, installed, principal, scope, memory| {
                let diagnostic = prepare_capability(
                    runtime, request, execution, installed, principal, scope, diagnostic, memory,
                )?;
                Ok((None, diagnostic))
            },
        )
    }

    /// Both independent current capabilities bind to one fresh Inspection session.
    pub fn execute_governed<
        MetadataCapability,
        MetadataOperation,
        MetadataInput,
        DiagnosticCapability,
        DiagnosticOperation,
        DiagnosticInput,
    >(
        self,
        metadata: WorthQueryAdmittedApplicationCapabilityAccess<
            Schema,
            MetadataCapability,
            MetadataOperation,
            MetadataInput,
        >,
        diagnostic: WorthQueryAdmittedApplicationCapabilityAccess<
            Schema,
            DiagnosticCapability,
            DiagnosticOperation,
            DiagnosticInput,
        >,
    ) -> Result<WorthQueryComparedApplicationInspection<'o>, WorthQueryApplicationInspectionDenial>
    where
        MetadataInput: ApplicationCapabilityRequest<
            Schema,
            MetadataCapability,
            Scope = <Binding::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Scope,
        >,
        DiagnosticInput: ApplicationCapabilityRequest<
            Schema,
            DiagnosticCapability,
            Scope = <Binding::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Scope,
        >,
    {
        let runtime = self.0.request.runtime;
        let request = self.0.request.request;
        self.0.request.execute_comparison_with(
            self.0.before,
            self.0.source,
            |execution, installed, principal, scope, memory| {
                let metadata = prepare_capability(
                    runtime, request, execution, installed, principal, scope, metadata, memory,
                )?;
                let diagnostic = prepare_capability(
                    runtime, request, execution, installed, principal, scope, diagnostic, memory,
                )?;
                Ok((Some(metadata), diagnostic))
            },
        )
    }
}
