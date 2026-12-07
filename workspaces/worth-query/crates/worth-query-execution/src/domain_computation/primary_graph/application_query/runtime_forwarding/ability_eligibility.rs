//! Forwards fact-free ability eligibility onto `worth-query-execution-query`.

use std::num::NonZeroUsize;

use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::{
    ApplicationBindingContext, ApplicationSchema,
};
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_query_execution_query::facade::domain_computation::authorization::eligibility::{
    WorthQueryAbilityEligibility, WorthQueryAbilityEligibilityDenial, WorthQueryAbilityKey,
    WorthQueryAccessibleScopePage, WorthQueryEligibilityBasis, WorthQueryEligibilityQuestion,
    WorthQueryScopeEligibilityBatch, WorthQueryScopeEligibilityQuestion,
};
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn observed_call<
        C: worth_query_declaration::facade::application_schema::observed::WorthObservedChannel<Schema>,
    >(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        branch: crate::facade::product::WorthQueryProductBranch,
        asker: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        key: C::Key,
        call: crate::facade::observed::WorthQueryObservedCall<C::Value>,
    ) -> Result<
        crate::facade::observed::WorthQueryObservedOutcome<C::Value>,
        crate::facade::observed::ObservedDenial,
    > {
        self.inner
            .observed_call::<C>(phase, branch, asker, request, key, call)
    }

    /// The asker's own verdict; see the execution-query owner.
    pub fn observe_asker_eligibility<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        basis: WorthQueryEligibilityBasis<'_>,
        asker: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        question: &WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>,
    ) -> Result<WorthQueryAbilityEligibility, WorthQueryAbilityEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone,
    {
        self.inner
            .observe_asker_eligibility(phase, basis, asker, request, question)
    }

    /// Per-candidate verdicts behind the asker's disclosure; see the
    /// execution-query owner.
    pub fn observe_roster_eligibility<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        basis: WorthQueryEligibilityBasis<'_>,
        asker: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        question: &WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>,
        disclosure: WorthQueryAbilityKey,
        candidates: &[WorthQueryExternalPrincipalIdentity],
    ) -> Result<Vec<WorthQueryAbilityEligibility>, WorthQueryAbilityEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone,
    {
        self.inner.observe_roster_eligibility(
            phase, basis, asker, request, question, disclosure, candidates,
        )
    }

    /// Batch scope eligibility (`check_many`); see the execution-query owner.
    pub fn observe_scope_batch_eligibility<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        basis: WorthQueryEligibilityBasis<'_>,
        asker: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
        candidates: &[Field::Value],
    ) -> Result<WorthQueryScopeEligibilityBatch<Field::Value>, WorthQueryAbilityEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone + Ord,
    {
        self.inner
            .observe_scope_batch_eligibility(phase, basis, asker, request, question, candidates)
    }

    /// Branch-pruned, keyset-paginated accessible scopes (`lookup_resources`);
    /// see the execution-query owner.
    pub fn observe_accessible_scopes<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        basis: WorthQueryEligibilityBasis<'_>,
        asker: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
        width: NonZeroUsize,
        after: Option<&Field::Value>,
    ) -> Result<WorthQueryAccessibleScopePage<Field::Value>, WorthQueryAbilityEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone + Ord,
    {
        self.inner
            .observe_accessible_scopes(phase, basis, asker, request, question, width, after)
    }
}
