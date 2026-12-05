//! Join every Native-discovered scope through the existing registered rule.
use crate::contracts::identity::data::record_ids::EntityId;
use crate::contracts::validation::data::custom_rule::errors::{
    CustomInvariantExecutionError, CustomInvariantFailure, CustomInvariantPreparationError,
    CustomInvariantVerdict, PreparedCustomInvariantExecutionOutcome as Outcome,
};
use crate::contracts::validation::data::rule_id::CustomInvariantSemanticIdentity;
use crate::validation::candidate_source::ManagedIndexSourceProgram;
use crate::validation::custom_rule::managed_source::ManagedSourceInvocation;
use crate::validation::custom_rule::registration::{
    ErasedCustomInvariantRule, FailedPreparedCustomInvariantExecution,
    PreparedCustomInvariantExecution,
};
use crate::validation::custom_rule::{
    CustomInvariantExecutionContext, CustomInvariantLeaseBudget, CustomInvariantScopePlanner,
    CustomInvariantWorkMeter,
};
use crate::validation::engine::InvariantRuntimeView;
use std::sync::Arc;

pub(super) struct ManagedSourceRule {
    inner: Arc<dyn ErasedCustomInvariantRule>,
    sources: Arc<[ManagedIndexSourceProgram]>,
    identity: CustomInvariantSemanticIdentity,
    dispatch_by_source: bool,
}

impl ManagedSourceRule {
    pub(super) fn new(
        inner: Arc<dyn ErasedCustomInvariantRule>,
        sources: Arc<[ManagedIndexSourceProgram]>,
        identity: CustomInvariantSemanticIdentity,
        dispatch_by_source: bool,
    ) -> Self {
        Self {
            inner,
            sources,
            identity,
            dispatch_by_source,
        }
    }

    fn scopes(
        &self,
        planner: &CustomInvariantScopePlanner<'_>,
    ) -> Result<Vec<EntityId>, Arc<dyn PreparedCustomInvariantExecution>> {
        crate::validation::candidate_source::observed_scopes(
            &self.sources,
            &planner.committed_relations(),
            &planner.relations(),
        )
        .map_err(|cause| {
            self.failed(
                planner,
                format!("managed Source invocation refused: {cause:?}"),
            )
        })
    }

    fn failed(
        &self,
        planner: &CustomInvariantScopePlanner<'_>,
        detail: impl Into<Arc<str>>,
    ) -> Arc<dyn PreparedCustomInvariantExecution> {
        Arc::new(FailedPreparedCustomInvariantExecution {
            failure: CustomInvariantFailure::preparation_error(
                &self.identity,
                CustomInvariantPreparationError::new(detail),
            ),
            work: planner.work_meter(),
        })
    }
}

impl ErasedCustomInvariantRule for ManagedSourceRule {
    fn supports_checked_preparation(&self) -> bool {
        self.inner.supports_checked_preparation()
    }

    fn prepare(
        &self,
        runtime: &InvariantRuntimeView,
        planner: &mut CustomInvariantScopePlanner<'_>,
        checked: Option<&dyn CustomInvariantLeaseBudget>,
    ) -> Option<Arc<dyn PreparedCustomInvariantExecution>> {
        let scopes = self.dispatch_by_source.then(|| self.scopes(planner));
        let scopes = match scopes {
            Some(Err(failed)) => return Some(failed),
            Some(Ok(scopes)) => scopes,
            None => Vec::new(),
        };
        let ordinary = (!self.dispatch_by_source).then_some(None);
        let count = scopes.len() + usize::from(ordinary.is_some());
        let work = planner.work_meter();
        let Some(bytes) = count
            .checked_mul(size_of::<(
                ManagedSourceInvocation,
                Arc<dyn PreparedCustomInvariantExecution>,
            )>())
            .and_then(|n| n.checked_add(size_of::<ScopedExecutions>()))
            .and_then(|n| u64::try_from(n).ok())
        else {
            work.mark_exceeded();
            return Some(self.failed(planner, "managed Source invocation storage overflow"));
        };
        if !work.claim_result(bytes) {
            return Some(self.failed(planner, "managed Source invocation allocation refused"));
        }
        let mut children = Vec::new();
        if children.try_reserve_exact(count).is_err() {
            work.mark_exceeded();
            return Some(self.failed(planner, "managed Source invocation allocation failed"));
        }
        for scope in ordinary.into_iter().chain(scopes.into_iter().map(Some)) {
            if planner.check_live().is_err() || !work.checkpoint(1) {
                return Some(self.failed(planner, "managed Source invocation stopped"));
            }
            // Restored on every ordinary return. A panicking rule is caught by
            // its existing adapter; this owner never opens a replacement request.
            let invocation = ManagedSourceInvocation {
                scope,
                sources: self.sources.clone(),
            };
            let previous = planner.managed_scope.replace(invocation.clone());
            let child = self.inner.prepare(runtime, planner, checked);
            planner.managed_scope = previous;
            children.push((invocation, child?));
        }
        Some(Arc::new(ScopedExecutions {
            children,
            work,
            identity: self.identity.clone(),
            checked_support: self.inner.supports_checked_preparation(),
        }))
    }
}

struct ScopedExecutions {
    children: Vec<(
        ManagedSourceInvocation,
        Arc<dyn PreparedCustomInvariantExecution>,
    )>,
    work: CustomInvariantWorkMeter,
    identity: CustomInvariantSemanticIdentity,
    checked_support: bool,
}

impl ScopedExecutions {
    fn failure(&self, detail: &'static str) -> Outcome {
        Outcome::Failure(CustomInvariantFailure::execution_error(
            &self.identity,
            CustomInvariantExecutionError::new(detail),
        ))
    }
}

impl PreparedCustomInvariantExecution for ScopedExecutions {
    fn evaluate(
        &self,
        context: &CustomInvariantExecutionContext<'_>,
        checked: Option<&dyn CustomInvariantLeaseBudget>,
    ) -> Option<Outcome> {
        // Refuse the checked entrance before executing any child. Serial fallback
        // can then take the ordinary entrance without replaying a partial group.
        if checked.is_some() && !self.checked_support {
            return None;
        }
        for (invocation, child) in &self.children {
            if context.check_live().is_err() {
                return Some(self.failure("original managed Source request stopped"));
            }
            let outcome = context
                .in_managed_source_invocation(invocation.clone(), |context| {
                    child.evaluate(context, checked)
                })
                .unwrap_or_else(|| self.failure("managed Source rule returned no verdict"));
            if !matches!(outcome, Outcome::Verdict(CustomInvariantVerdict::Pass)) {
                return Some(outcome);
            }
        }
        Some(Outcome::Verdict(CustomInvariantVerdict::Pass))
    }

    fn work_meter(&self) -> CustomInvariantWorkMeter {
        self.work.clone()
    }
}
