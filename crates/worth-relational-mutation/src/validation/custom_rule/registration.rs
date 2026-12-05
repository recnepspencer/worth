use crate::validation::candidate_source::ManagedIndexSourceProgram;
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe, RefUnwindSafe, UnwindSafe};
use std::sync::Arc;

use crate::validation::engine::InvariantRuntimeView;

pub mod descriptor;
pub mod managed_source;
pub use descriptor::CustomInvariantRegistrationError;
pub mod panic_value;
use panic_value::panic_value_message;

use super::execution_context::CustomInvariantExecutionContext;
use super::scope_planner::CustomInvariantScopePlanner;
use crate::contracts::validation::data::custom_rule::errors::{
    CustomInvariantExecutionError, CustomInvariantFailure, CustomInvariantFailureKind,
    CustomInvariantFailurePhase, CustomInvariantPreparationError, CustomInvariantVerdict,
    PreparedCustomInvariantExecutionOutcome as Outcome,
};
use crate::contracts::validation::data::descriptor::CustomInvariantDescriptor;
use crate::contracts::validation::data::rule_id::{
    CustomInvariantRuleId, CustomInvariantSemanticIdentity,
};

pub trait CustomInvariantRule: Send + Sync + RefUnwindSafe + 'static {
    type Scope: Send + Sync + 'static;

    fn descriptor(&self) -> CustomInvariantDescriptor;

    fn prepare_scope(
        &self,
        planner: &mut CustomInvariantScopePlanner<'_>,
    ) -> Result<Self::Scope, CustomInvariantPreparationError>;

    fn supports_checked_preparation(&self) -> bool {
        false
    }

    fn prepare_scope_checked(
        &self,
        _planner: &mut CustomInvariantScopePlanner<'_>,
        _budget: &dyn CustomInvariantLeaseBudget,
    ) -> Option<Result<Self::Scope, CustomInvariantPreparationError>> {
        None
    }

    fn evaluate(
        &self,
        context: &CustomInvariantExecutionContext<'_>,
        scope: &Self::Scope,
    ) -> Result<CustomInvariantVerdict, CustomInvariantExecutionError>;

    /// Opt in to multiworker execution by checkpointing every candidate and
    /// claiming retained output before growth. Other rules run on serial backings.
    fn evaluate_checked(
        &self,
        _context: &CustomInvariantExecutionContext<'_>,
        _scope: &Self::Scope,
        _budget: &dyn CustomInvariantLeaseBudget,
    ) -> Option<Result<CustomInvariantVerdict, CustomInvariantExecutionError>> {
        None
    }
}

pub trait CustomInvariantLeaseBudget {
    fn checkpoint(&self, units: u64) -> bool;
    fn claim_result(&self, bytes: u64) -> bool;
    fn claim_scratch(&self, bytes: u64) -> bool;
    fn check_scratch_peak(&self, bytes: u64) -> bool;
}

pub(crate) trait PreparedCustomInvariantExecution: Send + Sync {
    fn evaluate(
        &self,
        context: &CustomInvariantExecutionContext<'_>,
        checked: Option<&dyn CustomInvariantLeaseBudget>,
    ) -> Option<Outcome>;

    fn work_meter(&self) -> super::CustomInvariantWorkMeter;
}

pub(crate) trait ErasedCustomInvariantRule: Send + Sync {
    fn supports_checked_preparation(&self) -> bool;

    fn prepare(
        &self,
        runtime: &InvariantRuntimeView,
        planner: &mut CustomInvariantScopePlanner<'_>,
        checked: Option<&dyn CustomInvariantLeaseBudget>,
    ) -> Option<Arc<dyn PreparedCustomInvariantExecution>>;
}

struct CustomInvariantAdapter<R: CustomInvariantRule> {
    rule: Arc<R>,
    identity: CustomInvariantSemanticIdentity,
}

struct PreparedCustomInvariantAdapter<R: CustomInvariantRule> {
    rule: Arc<R>,
    identity: CustomInvariantSemanticIdentity,
    scope: R::Scope,
    work: super::CustomInvariantWorkMeter,
}

struct FailedPreparedCustomInvariantExecution {
    failure: CustomInvariantFailure,
    work: super::CustomInvariantWorkMeter,
}

impl<R: CustomInvariantRule> PreparedCustomInvariantExecution
    for PreparedCustomInvariantAdapter<R>
{
    fn evaluate(
        &self,
        context: &CustomInvariantExecutionContext<'_>,
        checked: Option<&dyn CustomInvariantLeaseBudget>,
    ) -> Option<Outcome> {
        if self.work.exceeded() {
            return Some(self.execution_failure(
                "custom invariant execution exhausted its installed work budget",
            ));
        }
        if checked.is_none() {
            context
                .performance_access()
                .count_custom_invariant_execution();
        }
        self.run(|| match checked {
            Some(budget) => self.rule.evaluate_checked(context, &self.scope, budget),
            None => Some(self.rule.evaluate(context, &self.scope)),
        })
    }

    fn work_meter(&self) -> super::CustomInvariantWorkMeter {
        self.work.clone()
    }
}

impl<R: CustomInvariantRule> PreparedCustomInvariantAdapter<R> {
    fn execution_failure(&self, detail: &'static str) -> Outcome {
        Outcome::Failure(CustomInvariantFailure::execution_error(
            &self.identity,
            CustomInvariantExecutionError::new(detail),
        ))
    }

    fn run(
        &self,
        evaluate: impl FnOnce() -> Option<Result<CustomInvariantVerdict, CustomInvariantExecutionError>>,
    ) -> Option<Outcome> {
        let result = run_custom_rule_safely(
            &self.identity,
            CustomInvariantFailurePhase::Execution,
            evaluate,
        );
        Some(match result.transpose()? {
            Ok(Ok(verdict)) => Outcome::Verdict(verdict),
            Ok(Err(error)) => Outcome::Failure(CustomInvariantFailure::execution_error(
                &self.identity,
                error,
            )),
            Err(failure) => Outcome::Failure(failure),
        })
    }
}

impl PreparedCustomInvariantExecution for FailedPreparedCustomInvariantExecution {
    fn evaluate(
        &self,
        _context: &CustomInvariantExecutionContext<'_>,
        _checked: Option<&dyn CustomInvariantLeaseBudget>,
    ) -> Option<Outcome> {
        Some(Outcome::Failure(self.failure.clone()))
    }

    fn work_meter(&self) -> super::CustomInvariantWorkMeter {
        self.work.clone()
    }
}

impl<R: CustomInvariantRule> ErasedCustomInvariantRule for CustomInvariantAdapter<R> {
    fn supports_checked_preparation(&self) -> bool {
        self.rule.supports_checked_preparation()
    }

    fn prepare(
        &self,
        runtime: &InvariantRuntimeView,
        planner: &mut CustomInvariantScopePlanner<'_>,
        checked: Option<&dyn CustomInvariantLeaseBudget>,
    ) -> Option<Arc<dyn PreparedCustomInvariantExecution>> {
        let work = planner.work_meter();
        if work.exceeded() {
            return Some(self.missing_scope(planner));
        }
        let performance = runtime.performance_access();
        performance.count_custom_invariant_preparation();
        let result = run_custom_rule_safely(
            &self.identity,
            CustomInvariantFailurePhase::Preparation,
            || match checked {
                Some(budget) => self.rule.prepare_scope_checked(planner, budget),
                None => Some(self.rule.prepare_scope(planner)),
            },
        );
        let failure = match result.transpose()? {
            Ok(Ok(scope)) => {
                return Some(Arc::new(PreparedCustomInvariantAdapter {
                    rule: Arc::clone(&self.rule),
                    identity: self.identity.clone(),
                    scope,
                    work,
                }))
            }
            Ok(Err(error)) => CustomInvariantFailure::preparation_error(&self.identity, error),
            Err(failure) => {
                if checked.is_none() && failure.kind == CustomInvariantFailureKind::Panic {
                    performance.count_custom_invariant_panic();
                }
                failure
            }
        };
        Some(Arc::new(FailedPreparedCustomInvariantExecution {
            failure,
            work,
        }))
    }
}

impl<R: CustomInvariantRule> CustomInvariantAdapter<R> {
    fn missing_scope(
        &self,
        planner: &CustomInvariantScopePlanner<'_>,
    ) -> Arc<dyn PreparedCustomInvariantExecution> {
        Arc::new(FailedPreparedCustomInvariantExecution {
            failure: CustomInvariantFailure::preparation_error(
                &self.identity,
                CustomInvariantPreparationError::new(
                    "custom invariant scope exhausted its installed work budget",
                ),
            ),
            work: planner.work_meter(),
        })
    }
}

fn run_custom_rule_safely<T>(
    identity: &CustomInvariantSemanticIdentity,
    phase: CustomInvariantFailurePhase,
    run: impl FnOnce() -> T,
) -> Result<T, CustomInvariantFailure> {
    catch_unwind(AssertUnwindSafe(run)).map_err(|panic_value| {
        CustomInvariantFailure::panic(identity, phase, panic_value_message(panic_value))
    })
}

#[derive(Clone)]
pub struct CustomInvariantRegistration {
    descriptor: CustomInvariantDescriptor,
    executable: Arc<dyn ErasedCustomInvariantRule>,
    managed_sources: Arc<[ManagedIndexSourceProgram]>,
    dispatch_by_source: bool,
}

impl fmt::Debug for CustomInvariantRegistration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CustomInvariantRegistration")
            .field("descriptor", &self.descriptor)
            .finish_non_exhaustive()
    }
}

impl CustomInvariantRegistration {
    pub(crate) fn supports_checked_preparation(&self) -> bool {
        self.executable.supports_checked_preparation()
    }
    pub fn new<R>(rule: R) -> Result<Self, CustomInvariantRegistrationError>
    where
        R: CustomInvariantRule + UnwindSafe,
    {
        let descriptor = rule.descriptor();
        Self::validate_descriptor(&descriptor)?;
        let executable = Arc::new(CustomInvariantAdapter {
            rule: Arc::new(rule),
            identity: descriptor.identity.clone(),
        });
        Ok(Self {
            descriptor,
            executable,
            managed_sources: Arc::from([]),
            dispatch_by_source: false,
        })
    }

    pub fn descriptor(&self) -> &CustomInvariantDescriptor {
        &self.descriptor
    }

    pub fn execution_point(
        &self,
    ) -> crate::contracts::validation::data::execution::InvariantExecutionPoint {
        self.descriptor.operational.execution_point
    }

    pub fn groups(&self) -> crate::contracts::validation::data::groups::InvariantGroupSet {
        self.descriptor.operational.groups
    }

    pub fn cost_class(&self) -> crate::contracts::validation::data::groups::InvariantCostClass {
        self.descriptor.operational.cost_class
    }

    pub fn failure_effect(
        &self,
    ) -> crate::contracts::validation::data::execution::InvariantFailureEffect {
        self.descriptor.operational.failure_effect
    }

    pub fn maximum_work_units(&self) -> Option<std::num::NonZeroU64> {
        self.descriptor.operational.maximum_work_units
    }

    pub fn access_contract(
        &self,
    ) -> &crate::contracts::validation::data::descriptor::CustomInvariantAccessContract {
        &self.descriptor.operational.access
    }

    pub fn rule_id(&self) -> &CustomInvariantRuleId {
        &self.descriptor.identity.rule_id
    }

    pub(crate) fn dispatched_sources(&self) -> Option<&Arc<[ManagedIndexSourceProgram]>> {
        self.dispatch_by_source.then_some(&self.managed_sources)
    }

    pub(crate) fn executable(&self) -> &Arc<dyn ErasedCustomInvariantRule> {
        &self.executable
    }
}

mod source_catalog;
pub use source_catalog::CustomInvariantSourceCatalogOwnerPort;
