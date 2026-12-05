use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Batch scope eligibility (`check_many`): a candidate is eligible when
    /// some scope the asker reaches carries it as its key. Candidates are
    /// never looked up among scopes the asker cannot reach, so the verdicts
    /// disclose nothing about those.
    pub fn observe_scope_batch_eligibility<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        basis: WorthQueryEligibilityBasis<'_>,
        asker: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
        candidates: &[Field::Value],
    ) -> Result<WorthQueryScopeEligibilityBatch<Field::Value>, Denial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone + Ord,
    {
        let reachable = match self.reachable_keys(phase, basis, asker, request, question)? {
            Ok(reachable) => reachable,
            Err(refusal) => {
                let verdict = Verdict::of_refusal(refusal);
                let entries = candidates.iter().cloned().map(|v| (v, verdict)).collect();
                return Ok(WorthQueryScopeEligibilityBatch {
                    entries,
                    short_circuited_empty: true,
                    reused_cache: false,
                });
            }
        };
        let entries = candidates
            .iter()
            .map(|candidate| {
                let eligible = reachable.contains::<Field>(candidate);
                (candidate.clone(), Verdict::of_policy(eligible))
            })
            .collect();
        Ok(WorthQueryScopeEligibilityBatch {
            entries,
            short_circuited_empty: reachable.is_empty(),
            reused_cache: reachable.reused_cache,
        })
    }

    /// Branch-pruned, keyset-paginated list scoping (`lookup_resources`):
    /// the distinct keys of the scopes the asker reaches, ascending, read only
    /// from reachable entities.
    pub fn observe_accessible_scopes<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        basis: WorthQueryEligibilityBasis<'_>,
        asker: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
        width: NonZeroUsize,
        after: Option<&Field::Value>,
    ) -> Result<WorthQueryAccessibleScopePage<Field::Value>, Denial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone + Ord,
    {
        let reachable = self
            .reachable_keys(phase, basis, asker, request, question)?
            .unwrap_or_default();
        let (scopes, has_more) = reachable.page::<Field>(width, after);
        let next_cursor = if has_more {
            scopes.last().cloned()
        } else {
            None
        };
        Ok(WorthQueryAccessibleScopePage {
            scopes,
            has_more,
            next_cursor,
            total_reachable: reachable.len(),
            short_circuited_empty: reachable.is_empty(),
            reused_cache: reachable.reused_cache,
        })
    }
}
