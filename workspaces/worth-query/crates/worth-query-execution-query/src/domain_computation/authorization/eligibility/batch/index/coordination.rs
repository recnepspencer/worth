use super::super::reach::ResolvedAsker;
use super::super::Denial;
use super::super::WorthQueryEligibilityBasis;
use super::super::WorthQueryScopeEligibilityQuestion;
use super::*;
use crate::domain_computation::authorization::eligibility::prepared::with_relational;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::primary_graph::resolution::WorthQueryCandidatePrincipalRefusal;
use crate::domain_computation::primary_graph::WorthQueryEntityResolutionDenial;
use crate::domain_computation::primary_graph::WorthQueryEntityResolutionDenialKind;
use crate::domain_computation::primary_graph::WorthQueryEntityResolutionRefusalKind;
use std::any::TypeId;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_declaration::facade::application_schema::ApplicationBindingContext;
use worth_query_execution_attempt::facade::domain_computation::authorization::subject_reach_cache::ScopeKeyIndexKey;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub(in crate::domain_computation::authorization::eligibility::batch) fn reachable_keys<
        Context,
        Ability,
        Field,
    >(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        basis: WorthQueryEligibilityBasis<'_>,
        asker: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
    ) -> Result<Result<ReachableKeys, WorthQueryCandidatePrincipalRefusal>, Denial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Ord,
    {
        let (execution, head, pinned, requirement, asker_state, mut native) =
            self.prepare_scope_reach(phase, basis, asker, request, question)?;
        let principal = match asker_state {
            ResolvedAsker::Admitted(id) => id,
            ResolvedAsker::Refused(refusal) => return Ok(Err(refusal)),
        };
        let subject = pinned.as_ref().unwrap_or(&head);
        let Some(reach) = self.resolve_governed_subject_reach(
            &execution,
            subject,
            pinned.is_some(),
            principal,
            requirement,
            &mut native,
        )?
        else {
            return Ok(Ok(ReachableKeys::default()));
        };
        let mut reachable = ReachableKeys {
            index: None,
            reused_cache: reach.reused_cache,
        };
        if !reach.base.is_empty() {
            let field = question.field();
            let column = subject.record_selection(field).map_err(Denial::Scope)?;
            let aspect = column.recipe().locus().aspect();
            let commit = subject
                .product()
                .observation()
                .basis()
                .relational_basis()
                .observation()
                .commit_id();
            let key = ScopeKeyIndexKey::new(
                (
                    field.entity(),
                    Arc::from(aspect),
                    field.field(),
                    TypeId::of::<Field::Binding>(),
                ),
                &reach.base,
            );
            let cache = self.authorization.subject_reach_cache();
            reachable.index = with_relational(
                self,
                &execution,
                &mut native,
                field.entity(),
                |graph, relational| {
                    if let Some(index) = cache.scope_key_index(
                        &key,
                        &reach.ceilings,
                        (&execution, relational, commit),
                    ) {
                        return Ok(Some(index));
                    }
                    let Some((keys, footprint)) = build_scope_key_index(
                        (graph, relational),
                        &execution,
                        subject,
                        field,
                        aspect,
                        request,
                        &reach,
                    )?
                    else {
                        return Ok(None);
                    };
                    Ok(Some(cache.keep_scope_key_index(
                        key,
                        &reach.base,
                        &reach.ceilings,
                        (commit, keys, footprint),
                    )))
                },
            )?;
            if reachable.index.is_none() {
                return Err(Denial::Scope(WorthQueryEntityResolutionDenial::new(
                    WorthQueryEntityResolutionDenialKind::Refused(
                        WorthQueryEntityResolutionRefusalKind::FieldNotInstalled,
                    ),
                    field.field(),
                )));
            }
        }
        Ok(Ok(reachable))
    }
}
