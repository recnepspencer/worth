use worth_relational::facade::runtime::{
    CustomInvariantDescriptor, CustomInvariantExecutionContext, CustomInvariantExecutionError,
    CustomInvariantLeaseBudget, CustomInvariantPreparationError, CustomInvariantRegistration,
    CustomInvariantRule, CustomInvariantScopePlanner, CustomInvariantVerdict,
};

use super::program_selection::{WorthQueryProgramRuleSelection, WorthQueryProgramRuleStanding};
use super::WorthQueryApplicationInvariantRule;
use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationSchemaBindingIdentity,
};

pub trait ErasedApplicationInvariantRule<Schema>: Send
where
    Schema: ApplicationSchema,
{
    fn into_registration(
        self: Box<Self>,
        descriptor: CustomInvariantDescriptor,
        binding_identity: ApplicationSchemaBindingIdentity,
        program_selection: Option<WorthQueryProgramRuleSelection>,
        content_fields: std::sync::Arc<super::content_fields::InvariantContentFields>,
    ) -> Result<CustomInvariantRegistration, String>;
}

impl<Schema, Rule> ErasedApplicationInvariantRule<Schema> for Rule
where
    Schema: ApplicationSchema,
    Rule: WorthQueryApplicationInvariantRule<Schema>,
{
    fn into_registration(
        self: Box<Self>,
        descriptor: CustomInvariantDescriptor,
        binding_identity: ApplicationSchemaBindingIdentity,
        program_selection: Option<WorthQueryProgramRuleSelection>,
        content_fields: std::sync::Arc<super::content_fields::InvariantContentFields>,
    ) -> Result<CustomInvariantRegistration, String> {
        super::refusal::maximum::<Rule::RefusalBinding>()?;
        CustomInvariantRegistration::new(InstalledApplicationInvariantRule {
            rule: *self,
            descriptor,
            binding_identity,
            program_selection,
            content_fields,
            _schema: std::marker::PhantomData,
        })
        .map_err(|denial| denial.to_string())
    }
}

struct InstalledApplicationInvariantRule<Schema, Rule> {
    rule: Rule,
    descriptor: CustomInvariantDescriptor,
    binding_identity: ApplicationSchemaBindingIdentity,
    program_selection: Option<WorthQueryProgramRuleSelection>,
    content_fields: std::sync::Arc<super::content_fields::InvariantContentFields>,
    _schema: std::marker::PhantomData<fn() -> Schema>,
}

struct InstalledApplicationInvariantScope<Scope> {
    rule_scope: Scope,
    preparation_reads: super::super::invariant_projection::WorthQueryInvariantProjectionWork,
    admission: std::sync::Arc<super::prepared_scope::ApplicationInvariantAdmission>,
}

impl<Schema, Rule> CustomInvariantRule for InstalledApplicationInvariantRule<Schema, Rule>
where
    Schema: ApplicationSchema,
    Rule: WorthQueryApplicationInvariantRule<Schema>,
{
    type Scope = InstalledApplicationInvariantScope<Rule::Scope>;

    fn descriptor(&self) -> CustomInvariantDescriptor {
        self.descriptor.clone()
    }

    fn prepare_scope(
        &self,
        planner: &mut CustomInvariantScopePlanner<'_>,
    ) -> Result<Self::Scope, CustomInvariantPreparationError> {
        planner.with_refusal_budget(|planner, budget| self.prepare_application(planner, budget))
    }

    fn supports_checked_preparation(&self) -> bool {
        Rule::USES_LEASE_BUDGET
    }

    fn prepare_scope_checked(
        &self,
        planner: &mut CustomInvariantScopePlanner<'_>,
        budget: &dyn CustomInvariantLeaseBudget,
    ) -> Option<Result<Self::Scope, CustomInvariantPreparationError>> {
        Rule::USES_LEASE_BUDGET.then(|| self.prepare_application(planner, budget))
    }

    fn evaluate_checked(
        &self,
        context: &CustomInvariantExecutionContext<'_>,
        scope: &Self::Scope,
        budget: &dyn CustomInvariantLeaseBudget,
    ) -> Option<Result<CustomInvariantVerdict, CustomInvariantExecutionError>> {
        Rule::USES_LEASE_BUDGET.then(|| self.evaluate_application(context, scope, budget))
    }

    fn evaluate(
        &self,
        context: &CustomInvariantExecutionContext<'_>,
        scope: &Self::Scope,
    ) -> Result<CustomInvariantVerdict, CustomInvariantExecutionError> {
        self.evaluate_application(context, scope, context.refusal_budget())
    }
}

impl<Schema, Rule> InstalledApplicationInvariantRule<Schema, Rule>
where
    Schema: ApplicationSchema,
    Rule: WorthQueryApplicationInvariantRule<Schema>,
{
    fn prepare_application(
        &self,
        planner: &mut CustomInvariantScopePlanner<'_>,
        budget: &dyn CustomInvariantLeaseBudget,
    ) -> Result<InstalledApplicationInvariantScope<Rule::Scope>, CustomInvariantPreparationError>
    {
        let mut planner = super::WorthQueryApplicationInvariantScopePlanner::new(
            planner,
            self.binding_identity.clone(),
            &self.content_fields,
            budget,
        )
        .map_err(preparation_denial)?;
        let prepared = self.rule.prepare_scope(&mut planner);
        let rule_scope = planner.check_content().and(prepared).map_err(|error| {
            super::refusal::preparation_error::<Rule::RefusalBinding>(error, budget)
        })?;
        Ok(InstalledApplicationInvariantScope {
            rule_scope,
            admission: planner.freeze_admission().map_err(preparation_denial)?,
            preparation_reads: planner.reads(),
        })
    }

    fn evaluate_application(
        &self,
        context: &CustomInvariantExecutionContext<'_>,
        scope: &InstalledApplicationInvariantScope<Rule::Scope>,
        budget: &dyn CustomInvariantLeaseBudget,
    ) -> Result<CustomInvariantVerdict, CustomInvariantExecutionError> {
        if let Some(selection) = &self.program_selection
            && selection.standing(context)? == WorthQueryProgramRuleStanding::Silent
        {
            return Ok(CustomInvariantVerdict::Pass);
        }
        let context = super::WorthQueryApplicationInvariantContext::new(
            context,
            self.binding_identity.clone(),
            std::sync::Arc::clone(&scope.admission),
            scope.preparation_reads,
            &self.content_fields,
            budget,
        );
        let verdict = self.rule.evaluate(&context, &scope.rule_scope);
        context
            .check_content()
            .and(verdict)
            .map_err(|error| super::refusal::execution_error::<Rule::RefusalBinding>(error, budget))
            .and_then(|verdict| super::refusal::encode::<Rule::RefusalBinding>(verdict, budget))
    }
}

fn preparation_denial(
    denial: super::WorthQueryInvariantAccessDenial,
) -> CustomInvariantPreparationError {
    CustomInvariantPreparationError::Cause(Box::new(
        worth_relational::facade::runtime::CustomInvariantFailureCause::Access(denial),
    ))
}
