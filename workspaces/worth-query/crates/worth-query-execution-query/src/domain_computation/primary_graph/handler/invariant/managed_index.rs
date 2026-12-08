//! Ordinary declared index queries use the admitted decision reader's original request.
use super::*;
use std::ops::RangeBounds;
use worth_query_declaration::facade::{
    application_query::{
        ApplicationManagedIndexQueryIntent, ApplicationQueryBinding, ApplicationQueryIntent,
        ApplicationQueryScopeResolution,
    },
    application_schema::ApplicationStructuredValueBinding,
};
use {
    crate::domain_computation::primary_graph::{
        application_query::managed_index::index_fold::{
            AdmittedOrderedIndexFold, IndexRows, WorthQueryManagedIndexFold,
            WorthQueryManagedIndexRangeFold,
        },
        WorthQueryApplicationProjection,
    },
    worth_query_execution_lineage::facade::handler_outcome::HandlerExecutionDenial,
};

use crate::domain_computation::primary_graph::invariant_projection::operation_reader::managed_index::{
    self as decision_index, IndexEntity,
};

type ParentRow<S, Parent> = <<<Parent as ApplicationQueryIntent<S>>::Binding as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;

type EntityHit<S, B> = (
    IndexEntity<S, B>,
    <<B as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value,
);
type SourceDelta<S, B> = (Vec<IndexEntity<S, B>>, Vec<IndexEntity<S, B>>);

impl<S: ApplicationSchema, Binding: ApplicationMutationBinding<S>>
    DecisionReader<'_, '_, '_, S, Binding>
{
    /// Read the declared managed Parent and retain its complete Source condition.
    /// A fresh Source READ and the original operation's declared reads are required.
    pub fn index_query<B>(
        &mut self,
        intent: B::Input,
    ) -> Result<
        Vec<<B::ResultBinding as ApplicationStructuredValueBinding>::Value>,
        HandlerExecutionDenial,
    >
    where
        B: ApplicationQueryBinding<S>,
        B::Input: ApplicationQueryIntent<S, Binding = B>,
        B::ScopeBinding: ApplicationQueryScopeResolution<S, B::PrincipalIdentity>,
        <B::ResultBinding as ApplicationStructuredValueBinding>::Value:
            WorthQueryApplicationProjection<S, B::Query>,
    {
        self.checkpoint().map_err(HandlerExecutionDenial::new)?;
        self.context_use
            .set(self.context_use.get().source_query_permission());
        crate::domain_computation::primary_graph::invariant_projection::operation_reader::managed_index::index_query::<S, Binding::Operation, B>(
            self.reader,
            self.source_query,
            intent,
        )
    }

    /// Probe a declared managed index and return its typed root entities and
    /// projected values in canonical entity order. Reads the committed basis
    /// or the coupled candidate and records the selection even when it is empty.
    pub fn index_query_entities<B>(
        &mut self,
        intent: B::Input,
    ) -> Result<Vec<EntityHit<S, B>>, HandlerExecutionDenial>
    where
        B: ApplicationQueryBinding<S>,
        B::Input: ApplicationManagedIndexQueryIntent<S, Binding = B>,
        B::ScopeBinding: ApplicationQueryScopeResolution<S, B::PrincipalIdentity>,
        <B::ResultBinding as ApplicationStructuredValueBinding>::Value:
            WorthQueryApplicationProjection<S, B::Query>,
    {
        self.checkpoint().map_err(HandlerExecutionDenial::new)?;
        self.context_use
            .set(self.context_use.get().source_query_permission());
        decision_index::index_query_entities::<S, Binding::Operation, B>(
            self.reader,
            self.source_query,
            intent,
        )
    }

    /// Read the committed and proposed entities whose materialized entries changed
    /// in this coupled edit's authored Source. The declared managed Parent selects
    /// the scope and carries READ permission. Its probe does not narrow the delta.
    /// Committed handles identify the before side. Proposed handles can be read
    /// on this candidate. The Source must have an admitted maintained before basis.
    pub fn observed_source_delta<B>(
        &mut self,
        intent: B::Input,
    ) -> Result<SourceDelta<S, B>, HandlerExecutionDenial>
    where
        B: ApplicationQueryBinding<S>,
        B::Input: ApplicationManagedIndexQueryIntent<S, Binding = B>,
        B::ScopeBinding: ApplicationQueryScopeResolution<S, B::PrincipalIdentity>,
        <B::ResultBinding as ApplicationStructuredValueBinding>::Value:
            WorthQueryApplicationProjection<S, B::Query>,
    {
        self.checkpoint().map_err(HandlerExecutionDenial::new)?;
        self.context_use
            .set(self.context_use.get().source_query_permission());
        decision_index::observed_source_delta::<S, Binding::Operation, B>(
            self.reader,
            self.source_query,
            intent,
        )
    }

    /// Fold the complete maintained Source of `I` in the Parent's scope.
    ///
    /// Same contract as [`Self::index_query`]: the operation declares the
    /// Parent and its projected fields, and the decision depends on the whole
    /// Source it folded. `parent` supplies the scope; its probe is not matched.
    pub fn index_root_summary<I, Parent>(
        &mut self,
        parent: Parent,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, HandlerExecutionDenial>
    where
        I: WorthQueryManagedIndexFold<S>,
        Parent: ApplicationManagedIndexQueryIntent<S, Index = I>,
        <Parent::Binding as ApplicationQueryBinding<S>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                S,
                <Parent::Binding as ApplicationQueryBinding<S>>::PrincipalIdentity,
            >,
        ParentRow<S, Parent>: WorthQueryApplicationProjection<
            S,
            <Parent::Binding as ApplicationQueryBinding<S>>::Query,
        >,
    {
        self.index_fold::<I, Parent>(parent, &IndexRows::all())
    }

    /// Fold the rows between two keys of the index's own order. A reversed
    /// range folds nothing. A coupled decision whose applied candidate changed
    /// this Source is refused, because only a committed root folds.
    pub fn index_range_summary<I, Parent>(
        &mut self,
        parent: Parent,
        keys: impl RangeBounds<I::Key>,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, HandlerExecutionDenial>
    where
        I: WorthQueryManagedIndexRangeFold<S>,
        Parent: ApplicationManagedIndexQueryIntent<S, Index = I>,
        <Parent::Binding as ApplicationQueryBinding<S>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                S,
                <Parent::Binding as ApplicationQueryBinding<S>>::PrincipalIdentity,
            >,
        ParentRow<S, Parent>: WorthQueryApplicationProjection<
            S,
            <Parent::Binding as ApplicationQueryBinding<S>>::Query,
        >,
    {
        self.index_fold::<I, Parent>(parent, &IndexRows::between(&keys))
    }

    fn index_fold<I, Parent>(
        &mut self,
        parent: Parent,
        rows: &IndexRows<'_, S, I>,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, HandlerExecutionDenial>
    where
        I: WorthQueryManagedIndexFold<S>,
        Parent: ApplicationManagedIndexQueryIntent<S, Index = I>,
        <Parent::Binding as ApplicationQueryBinding<S>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                S,
                <Parent::Binding as ApplicationQueryBinding<S>>::PrincipalIdentity,
            >,
        ParentRow<S, Parent>: WorthQueryApplicationProjection<
            S,
            <Parent::Binding as ApplicationQueryBinding<S>>::Query,
        >,
    {
        self.checkpoint().map_err(HandlerExecutionDenial::new)?;
        self.context_use
            .set(self.context_use.get().source_query_permission());
        crate::domain_computation::primary_graph::invariant_projection::operation_reader::managed_index::index_fold::<S, Binding::Operation, _>(
            self.reader,
            self.source_query,
            parent,
            rows,
        )
    }
}
