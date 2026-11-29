//! Post-read shaping within the same disclosure and execution request.

use worth_execution::ExecutionArray;
use worth_query_declaration::facade::{
    application_query::{
        ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeResolution,
    },
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::WorthQueryApplicationProjection;
use worth_query_publication::facade::application_entry::WorthQueryCollectionShapingDenial;

use super::{QueryBinding, QueryMarker, QueryRow, WorthQueryHostSession};

type QueryPrincipalIdentity<S, I> =
    <QueryBinding<S, I> as ApplicationQueryBinding<S>>::PrincipalIdentity;

type Denial = WorthQueryCollectionShapingDenial;

pub struct SessionCollection<'call, 'home, S: ApplicationSchema, P> {
    session: &'call WorthQueryHostSession<'home, S, P>,
}

impl<'home, S: ApplicationSchema, P> WorthQueryHostSession<'home, S, P> {
    pub fn collection(&self) -> SessionCollection<'_, 'home, S, P> {
        SessionCollection { session: self }
    }
}

impl<Schema: ApplicationSchema, Program> WorthQueryHostSession<'_, Schema, Program> {
    /// Fold the disclosed rows in query order under the Session's budget.
    pub fn query_summary<Intent, Summary: Copy>(
        &self,
        intent: Intent,
        identity: Summary,
        accumulate: impl FnMut(&mut Summary, &QueryRow<Schema, Intent>),
    ) -> Result<Summary, Denial>
    where
        Intent: ApplicationQueryIntent<Schema>,
        <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<Schema, QueryPrincipalIdentity<Schema, Intent>>,
        QueryRow<Schema, Intent>:
            WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
    {
        self.collection().summary(intent, identity, accumulate)
    }

    /// Calculate one derived value per disclosed row.
    pub fn query_derived<Intent, Value: Copy>(
        &self,
        intent: Intent,
        project: impl FnMut(&QueryRow<Schema, Intent>) -> Value,
    ) -> Result<ExecutionArray<Value>, Denial>
    where
        Intent: ApplicationQueryIntent<Schema>,
        <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<Schema, QueryPrincipalIdentity<Schema, Intent>>,
        QueryRow<Schema, Intent>:
            WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
    {
        self.collection().derived(intent, project)
    }

    /// Fold disclosed rows into groups and return groups in ascending key order.
    pub fn query_rollup<Intent, Key: Copy + Ord, Summary: Copy>(
        &self,
        intent: Intent,
        identity: Summary,
        key: impl FnMut(&QueryRow<Schema, Intent>) -> Key,
        accumulate: impl FnMut(&mut Summary, &QueryRow<Schema, Intent>),
    ) -> Result<ExecutionArray<(Key, Summary)>, Denial>
    where
        Intent: ApplicationQueryIntent<Schema>,
        <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<Schema, QueryPrincipalIdentity<Schema, Intent>>,
        QueryRow<Schema, Intent>:
            WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
    {
        self.collection().rollup(intent, identity, key, accumulate)
    }
}

impl<Schema: ApplicationSchema, Program> SessionCollection<'_, '_, Schema, Program> {
    /// Fold the disclosed rows in query order under the Session's budget.
    pub fn summary<Intent, Summary: Copy>(
        &self,
        intent: Intent,
        identity: Summary,
        accumulate: impl FnMut(&mut Summary, &QueryRow<Schema, Intent>),
    ) -> Result<Summary, Denial>
    where
        Intent: ApplicationQueryIntent<Schema>,
        <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<Schema, QueryPrincipalIdentity<Schema, Intent>>,
        QueryRow<Schema, Intent>:
            WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
    {
        self.session
            .with_query(intent, |query, phase| {
                query.query_summary_in_advancement(phase, identity, accumulate)
            })
            .map_err(Denial::from)?
    }

    /// Calculate one derived value per disclosed row.
    pub fn derived<Intent, Value: Copy>(
        &self,
        intent: Intent,
        project: impl FnMut(&QueryRow<Schema, Intent>) -> Value,
    ) -> Result<ExecutionArray<Value>, Denial>
    where
        Intent: ApplicationQueryIntent<Schema>,
        <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<Schema, QueryPrincipalIdentity<Schema, Intent>>,
        QueryRow<Schema, Intent>:
            WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
    {
        self.session
            .with_query(intent, |query, phase| {
                query.query_derived_in_advancement(phase, project)
            })
            .map_err(Denial::from)?
    }

    /// Fold disclosed rows into groups and return groups in ascending key order.
    pub fn rollup<Intent, Key: Copy + Ord, Summary: Copy>(
        &self,
        intent: Intent,
        identity: Summary,
        key: impl FnMut(&QueryRow<Schema, Intent>) -> Key,
        accumulate: impl FnMut(&mut Summary, &QueryRow<Schema, Intent>),
    ) -> Result<ExecutionArray<(Key, Summary)>, Denial>
    where
        Intent: ApplicationQueryIntent<Schema>,
        <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<Schema, QueryPrincipalIdentity<Schema, Intent>>,
        QueryRow<Schema, Intent>:
            WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
    {
        self.session
            .with_query(intent, |query, phase| {
                query.query_rollup_in_advancement(phase, identity, key, accumulate)
            })
            .map_err(Denial::from)?
    }
}
