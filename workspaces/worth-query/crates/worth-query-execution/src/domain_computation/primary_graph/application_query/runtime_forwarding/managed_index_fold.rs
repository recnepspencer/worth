//! Thin forwarding shims for managed-index folds onto `worth-query-execution-query`.
use std::ops::RangeBounds;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_declaration::facade::{
    application_query::{ApplicationQueryBinding, ApplicationQueryScopeBinding},
    application_schema::{ApplicationSchema, ApplicationStructuredValueBinding},
};
use worth_query_execution_query::facade::{
    domain_computation::primary_graph::application_query::managed_index::denial::WorthQueryManagedIndexDenial as Denial,
    ordered_index::{
        AdmittedOrderedIndexFold, WorthQueryManagedIndexFold, WorthQueryManagedIndexRangeFold,
    },
};
use worth_query_installation::facade::WorthQueryInstalledApplicationQueryBinding;
use {
    crate::domain_computation::primary_graph::{
        application_query::WorthQueryAdmittedApplicationQueryPlan,
        application_runtime::WorthQueryPrimaryGraphApplicationRuntime,
    },
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

type BoundPlan<'a, S, B> = WorthQueryAdmittedApplicationQueryPlan<
    'a,
    S,
    <B as ApplicationQueryBinding<S>>::Query,
    <<B as ApplicationQueryBinding<S>>::ParameterBinding as ApplicationStructuredValueBinding>::Value,
    <<B as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value,
    <B as ApplicationQueryBinding<S>>::Principal,
    <B as ApplicationQueryBinding<S>>::PrincipalIdentity,
    <<B as ApplicationQueryBinding<S>>::ScopeBinding as ApplicationQueryScopeBinding<S>>::Scope,
>;

impl<S: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<S> {
    pub fn fold_application_managed_index<
        B: ApplicationQueryBinding<S>,
        I: WorthQueryManagedIndexFold<S>,
    >(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        binding: &WorthQueryInstalledApplicationQueryBinding<S, B>,
        external: &WorthQueryAuthenticatedExternalPrincipal<S>,
        plan: BoundPlan<'_, S, B>,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, Denial> {
        self.inner
            .fold_application_managed_index::<B, I>(phase, binding, external, plan)
    }

    pub fn fold_application_managed_index_range<
        B: ApplicationQueryBinding<S>,
        I: WorthQueryManagedIndexRangeFold<S>,
    >(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        binding: &WorthQueryInstalledApplicationQueryBinding<S, B>,
        external: &WorthQueryAuthenticatedExternalPrincipal<S>,
        plan: BoundPlan<'_, S, B>,
        keys: impl RangeBounds<I::Key>,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, Denial> {
        self.inner
            .fold_application_managed_index_range::<B, I>(phase, binding, external, plan, keys)
    }
}
