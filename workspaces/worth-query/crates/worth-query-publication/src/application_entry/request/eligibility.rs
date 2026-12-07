//! Fact-free "who may act?" on an ordinary or retained request.
//!
//! The request's principal asks; the verdicts come from the installed policy
//! decision admission uses. No decision fact, grant or commit results.

use std::num::NonZeroUsize;

use super::{WorthQueryApplicationRequest, WorthQueryApplicationRetainedRequest};
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::ApplicationBindingContext;
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase;
use worth_query_execution::facade::eligibility::{
    WorthQueryAbilityEligibility, WorthQueryAbilityEligibilityDenial, WorthQueryAbilityKey,
    WorthQueryAccessibleScopePage, WorthQueryEligibilityBasis, WorthQueryEligibilityQuestion,
    WorthQueryScopeEligibilityBatch, WorthQueryScopeEligibilityQuestion,
};
use worth_query_installation::facade::ApplicationSchema;

type Verdicts = Result<Vec<WorthQueryAbilityEligibility>, WorthQueryAbilityEligibilityDenial>;

impl<Schema: ApplicationSchema> WorthQueryApplicationRequest<'_, '_, '_, Schema> {
    pub fn observed_call<
        C: worth_query_declaration::facade::application_schema::observed::WorthObservedChannel<Schema>,
    >(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        key: C::Key,
        call: worth_query_execution::facade::observed::WorthQueryObservedCall<C::Value>,
    ) -> Result<
        worth_query_execution::facade::observed::WorthQueryObservedOutcome<C::Value>,
        worth_query_execution::facade::observed::ObservedDenial,
    > {
        self.application.observed_call::<C>(
            phase,
            self.branch,
            self.principal,
            self.scope,
            key,
            call,
        )
    }

    /// The request principal's own verdict at this request's branch head.
    pub fn observe_eligibility<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        question: &WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>,
    ) -> Result<WorthQueryAbilityEligibility, WorthQueryAbilityEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone,
    {
        let basis = WorthQueryEligibilityBasis::Current(self.branch);
        self.application.observe_asker_eligibility(
            phase,
            basis,
            self.principal,
            self.scope,
            question,
        )
    }

    /// Per-candidate verdicts at this request's branch head, disclosed only
    /// when the request principal holds `disclosure` on the same scope.
    pub fn observe_roster_eligibility<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        question: &WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>,
        disclosure: WorthQueryAbilityKey,
        candidates: &[WorthQueryExternalPrincipalIdentity],
    ) -> Verdicts
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone,
    {
        let basis = WorthQueryEligibilityBasis::Current(self.branch);
        self.application.observe_roster_eligibility(
            phase,
            basis,
            self.principal,
            self.scope,
            question,
            disclosure,
            candidates,
        )
    }

    /// Batch scope eligibility (`check_many`) for this request principal at
    /// this request's branch head.
    pub fn observe_scope_batch_eligibility<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
        candidates: &[Field::Value],
    ) -> Result<WorthQueryScopeEligibilityBatch<Field::Value>, WorthQueryAbilityEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone + Ord,
    {
        let basis = WorthQueryEligibilityBasis::Current(self.branch);
        self.application.observe_scope_batch_eligibility(
            phase,
            basis,
            self.principal,
            self.scope,
            question,
            candidates,
        )
    }

    /// Branch-pruned, keyset-paginated accessible scopes (`lookup_resources`)
    /// for this request principal at this request's branch head.
    pub fn observe_accessible_scopes<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
        width: NonZeroUsize,
        after: Option<&Field::Value>,
    ) -> Result<WorthQueryAccessibleScopePage<Field::Value>, WorthQueryAbilityEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone + Ord,
    {
        let basis = WorthQueryEligibilityBasis::Current(self.branch);
        self.application.observe_accessible_scopes(
            phase,
            basis,
            self.principal,
            self.scope,
            question,
            width,
            after,
        )
    }
}

impl<Schema: ApplicationSchema> WorthQueryApplicationRetainedRequest<'_, '_, '_, Schema> {
    /// The request principal's own verdict as of the pinned commit; the
    /// principal is still admitted at the branch head.
    pub fn observe_eligibility<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        question: &WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>,
    ) -> Result<WorthQueryAbilityEligibility, WorthQueryAbilityEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone,
    {
        let basis = WorthQueryEligibilityBasis::Retained(&self.observation);
        self.application.observe_asker_eligibility(
            phase,
            basis,
            self.principal,
            self.scope,
            question,
        )
    }

    /// Per-candidate verdicts as of the pinned commit, disclosed only when the
    /// request principal is admitted and holds `disclosure` on the same scope
    /// at the branch head: a pin never widens who may see the roster.
    pub fn observe_roster_eligibility<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        question: &WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>,
        disclosure: WorthQueryAbilityKey,
        candidates: &[WorthQueryExternalPrincipalIdentity],
    ) -> Verdicts
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone,
    {
        let basis = WorthQueryEligibilityBasis::Retained(&self.observation);
        self.application.observe_roster_eligibility(
            phase,
            basis,
            self.principal,
            self.scope,
            question,
            disclosure,
            candidates,
        )
    }

    /// Batch scope eligibility (`check_many`) as of the pinned commit; the
    /// principal is still admitted at the branch head.
    pub fn observe_scope_batch_eligibility<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
        candidates: &[Field::Value],
    ) -> Result<WorthQueryScopeEligibilityBatch<Field::Value>, WorthQueryAbilityEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone + Ord,
    {
        let basis = WorthQueryEligibilityBasis::Retained(&self.observation);
        self.application.observe_scope_batch_eligibility(
            phase,
            basis,
            self.principal,
            self.scope,
            question,
            candidates,
        )
    }

    /// Branch-pruned, keyset-paginated accessible scopes (`lookup_resources`)
    /// as of the pinned commit; the principal is still admitted at the head.
    pub fn observe_accessible_scopes<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
        width: NonZeroUsize,
        after: Option<&Field::Value>,
    ) -> Result<WorthQueryAccessibleScopePage<Field::Value>, WorthQueryAbilityEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone + Ord,
    {
        let basis = WorthQueryEligibilityBasis::Retained(&self.observation);
        self.application.observe_accessible_scopes(
            phase,
            basis,
            self.principal,
            self.scope,
            question,
            width,
            after,
        )
    }
}
