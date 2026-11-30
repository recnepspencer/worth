//! Fold the maintained Source this Parent request may read.
use super::*;
use std::ops::RangeBounds;
use worth_query_execution::facade::ordered_index::{
    AdmittedOrderedIndexFold, WorthQueryManagedIndexFold, WorthQueryManagedIndexRangeFold,
};

impl<Schema, Intent> WorthQueryApplicationQueryRequest<'_, '_, '_, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
    <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
        ApplicationQueryScopeResolution<
            Schema,
            <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
        >,
{
    /// Folds every row of the Parent scope's Source, inside an already-admitted
    /// [`AdvancementPhase`]. The intent supplies the scope; its probe is not matched.
    pub fn fold_index_in_advancement<I: WorthQueryManagedIndexFold<Schema>>(
        self,
        phase: &AdvancementPhase<'_>,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, WorthQueryApplicationRequestQueryDenial> {
        self.with_admitted_query(phase, |application, binding, external, plan| {
            application
                .fold_application_managed_index::<_, I>(phase, binding, external, plan)
                .map_err(WorthQueryApplicationRequestQueryDenial::ManagedIndex)
        })
    }

    /// As [`Self::fold_index_in_advancement`], for the rows between two keys.
    pub fn fold_index_range_in_advancement<I: WorthQueryManagedIndexRangeFold<Schema>>(
        self,
        phase: &AdvancementPhase<'_>,
        keys: impl RangeBounds<I::Key>,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, WorthQueryApplicationRequestQueryDenial> {
        self.with_admitted_query(phase, |application, binding, external, plan| {
            application
                .fold_application_managed_index_range::<_, I>(phase, binding, external, plan, keys)
                .map_err(WorthQueryApplicationRequestQueryDenial::ManagedIndex)
        })
    }
}
