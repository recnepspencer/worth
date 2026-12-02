//! Batch scope eligibility (`eligible_scopes` / `check_many`) and
//! branch-pruned keyset-paginated list scoping (`accessible_scopes` /
//! `lookup_resources`) on [`WorthQueryHostSession`] and [`SessionAuthority`].

use std::num::NonZeroUsize;

use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::{
    ApplicationBindingContext, ApplicationSchema,
};
use worth_query_execution::facade::eligibility::{
    WorthQueryAccessibleScopePage, WorthQueryScopeEligibilityBatch,
    WorthQueryScopeEligibilityQuestion,
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationReadObservation;

use super::eligibility::WorthQueryEligibilityDenial;
use super::{SessionAuthority, WorthQueryHostSession};

impl<Schema: ApplicationSchema, Program> WorthQueryHostSession<'_, Schema, Program> {
    /// Batch scope eligibility (`check_many`): evaluates which candidate
    /// scopes this session's principal may exercise `question`'s ability on
    /// in one single-pass reachability evaluation.
    pub fn eligible_scopes<Context, Ability, Field>(
        &self,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
        candidates: &[Field::Value],
    ) -> Result<WorthQueryScopeEligibilityBatch<Field::Value>, WorthQueryEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone + Ord,
    {
        self.authority().eligible_scopes(question, candidates)
    }

    /// Branch-pruned, keyset-paginated accessible scopes (`lookup_resources`):
    /// lists scope identifiers this session's principal may exercise
    /// `question`'s ability on, short-circuiting outsiders without scanning
    /// unauthorized rows.
    pub fn accessible_scopes<Context, Ability, Field>(
        &self,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
        width: NonZeroUsize,
        after: Option<&Field::Value>,
    ) -> Result<WorthQueryAccessibleScopePage<Field::Value>, WorthQueryEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone + Ord,
    {
        self.authority().accessible_scopes(question, width, after)
    }
}

impl<Schema: ApplicationSchema, Program> SessionAuthority<'_, '_, Schema, Program> {
    /// Batch scope eligibility (`check_many`) at the branch head.
    pub fn eligible_scopes<Context, Ability, Field>(
        &self,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
        candidates: &[Field::Value],
    ) -> Result<WorthQueryScopeEligibilityBatch<Field::Value>, WorthQueryEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone + Ord,
    {
        observe_scope_batch(self.session, None, question, candidates)
    }

    /// Branch-pruned, keyset-paginated accessible scopes (`lookup_resources`)
    /// at the branch head.
    pub fn accessible_scopes<Context, Ability, Field>(
        &self,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
        width: NonZeroUsize,
        after: Option<&Field::Value>,
    ) -> Result<WorthQueryAccessibleScopePage<Field::Value>, WorthQueryEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone + Ord,
    {
        observe_accessible_scopes(self.session, None, question, width, after)
    }
}

pub(super) fn observe_scope_batch<Schema, Program, Context, Ability, Field>(
    session: &WorthQueryHostSession<'_, Schema, Program>,
    at: Option<&WorthQueryApplicationReadObservation>,
    question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
    candidates: &[Field::Value],
) -> Result<WorthQueryScopeEligibilityBatch<Field::Value>, WorthQueryEligibilityDenial>
where
    Schema: ApplicationSchema,
    Context: ApplicationBindingContext<Schema>,
    Field: RecordSelection,
    Field::Value: Clone + Ord,
{
    let scope = session.fresh_scope();
    let principal = session.call_principal();
    let request = session.request_as(&principal, &scope);
    session
        .with_funded_advancement(&scope, |phase| match at {
            None => request.observe_scope_batch_eligibility(&phase, question, candidates),
            Some(observation) => request
                .at(observation)
                .observe_scope_batch_eligibility(&phase, question, candidates),
        })
        .map_err(WorthQueryEligibilityDenial::ExecutionRequest)?
        .map_err(WorthQueryEligibilityDenial::Observation)
}

pub(super) fn observe_accessible_scopes<Schema, Program, Context, Ability, Field>(
    session: &WorthQueryHostSession<'_, Schema, Program>,
    at: Option<&WorthQueryApplicationReadObservation>,
    question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
    width: NonZeroUsize,
    after: Option<&Field::Value>,
) -> Result<WorthQueryAccessibleScopePage<Field::Value>, WorthQueryEligibilityDenial>
where
    Schema: ApplicationSchema,
    Context: ApplicationBindingContext<Schema>,
    Field: RecordSelection,
    Field::Value: Clone + Ord,
{
    let scope = session.fresh_scope();
    let principal = session.call_principal();
    let request = session.request_as(&principal, &scope);
    session
        .with_funded_advancement(&scope, |phase| match at {
            None => request.observe_accessible_scopes(&phase, question, width, after),
            Some(observation) => request
                .at(observation)
                .observe_accessible_scopes(&phase, question, width, after),
        })
        .map_err(WorthQueryEligibilityDenial::ExecutionRequest)?
        .map_err(WorthQueryEligibilityDenial::Observation)
}
