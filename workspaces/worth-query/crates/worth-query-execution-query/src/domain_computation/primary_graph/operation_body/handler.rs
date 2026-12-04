//! Lower installed literal guards/writes through the native handler phase owners.
use super::{WorthQueryOperationBodyDecision, WorthQueryOperationBodyDenial};
use {
    super::super::{CandidateWriter, DecisionReader, OperationHandler},
    worth_query_execution_lineage::facade::handler_outcome::{
        HandlerExecutionDenial, HandlerFailure, HandlerResult,
    },
};
#[path = "handler/candidate.rs"]
mod candidate;
#[path = "handler/creation_initializers.rs"]
mod creation_initializers;
mod retirement;
#[path = "handler/scope_expectations.rs"]
mod scope_expectations;
use std::marker::PhantomData;
use worth_query_declaration::facade::application_operation::{
    ApplicationMutationBinding, ApplicationMutationScopeBinding,
};
use worth_query_declaration::facade::application_schema::{
    ApplicationOperationBodyProgram, ApplicationOperationBodyScopeField,
};
use worth_query_execution_lineage::facade::ports::{
    OperationBodyDecisionInternalPort as _, OperationBodyDecisionParts,
};
use worth_query_installation::facade::ApplicationSchema;

type Scope<Schema, Binding> = <<Binding as ApplicationMutationBinding<Schema>>::ScopeBinding
    as ApplicationMutationScopeBinding<Schema>>::Scope;

pub struct OperationBodyHandler<Schema, Binding> {
    pub body: ApplicationOperationBodyProgram,
    pub(super) scope_deletion: Option<worth_query_declaration::facade::application_schema::ApplicationOperationProgramTarget>,
    pub values: Vec<super::value::InstalledBodyValue>,
    pub external_emission: Option<std::sync::Arc<worth_query_declaration::facade::application_schema::ApplicationOperationBodyExternalEffectRecipe>>,
    pub effect_emission: Option<std::sync::Arc<worth_query_declaration::facade::application_schema::ApplicationOperationBodyEffectRecipe>>,
    pub marker: PhantomData<fn() -> (Schema, Binding)>,
    pub input_bindings:
        Vec<worth_query_installation::facade::WorthQueryInstalledApplicationValueBinding>,
    pub outputs: Vec<super::output::InstalledBodyOutput>,
    pub selection_reads: Vec<
        worth_query_declaration::facade::application_schema::ApplicationOperationDecisionReadTarget,
    >,
    pub retirement_inputs:Vec<usize>,
    pub child_parents: Vec<usize>,
}

impl<Schema, Binding> OperationBodyHandler<Schema, Binding> {
    pub fn body(&self) -> &ApplicationOperationBodyProgram {
        &self.body
    }
}

impl<Schema, Binding> OperationHandler<Schema, Binding> for OperationBodyHandler<Schema, Binding>
where
    Schema: ApplicationSchema,
    Binding: ApplicationMutationBinding<
        Schema,
        Result = (),
        Denial = WorthQueryOperationBodyDenial,
        Decision = WorthQueryOperationBodyDecision<Schema, Scope<Schema, Binding>>,
    >,
{
    fn preflight_home_retirement(
        &mut self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), super::super::WorthQueryOperationHomeRetirementDenial> {
        self.preflight_inert_body_retirement(request)
    }

    fn advance_home_retirement(
        &mut self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        super::super::WorthQueryOperationHomeRetirementProgress,
        super::super::WorthQueryOperationHomeRetirementDenial,
    > {
        self.complete_inert_body_retirement(request)
    }

    fn decide(
        &self,
        input: &Binding::Input,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<Binding::Decision, HandlerFailure<Binding::Denial>> {
        match scope_expectations::evaluate(&self.body, reader) {
            HandlerResult::Completed(()) => {}
            HandlerResult::DomainDenied(cause) => return Err(HandlerFailure::Domain(cause)),
            HandlerResult::ExecutionDenied(cause) => return Err(HandlerFailure::Execution(cause)),
            HandlerResult::Cancelled => return Err(HandlerFailure::cancelled()),
            HandlerResult::DeadlineExceeded => return Err(HandlerFailure::deadline_exceeded()),
        }
        let findings = match reader.body_scope_requirements(&self.body) {
            Ok(findings) => findings,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        if let Some(unmet) = findings.findings().iter().find(|finding| {
            finding.status() == super::WorthQueryOperationBodyRequirementStatus::Unmet
        }) {
            return Err(HandlerFailure::Domain(match unmet.identity() {
                Some(identity) => WorthQueryOperationBodyDenial::DeclaredRequirementUnmet {
                    identity: identity.to_owned(),
                },
                None => {
                    let field = unmet.field().expect("intrinsic presence targets a field");
                    WorthQueryOperationBodyDenial::RequirementUnmet {
                        entity: field.entity().to_owned(),
                        aspect: field.aspect().to_owned(),
                        field: field.field().to_owned(),
                    }
                }
            }));
        }
        drop(findings);
        let selections = match reader.body_selections(&self.selection_reads) {
            Ok(selections) => selections,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        if let Err(cause) = super::output::require_related_outputs(&self.outputs, &selections) {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            )));
        }
        let sources = match reader.body_created_sources(&self.body, &selections) {
            HandlerResult::Completed(sources) => sources,
            HandlerResult::DomainDenied(cause) => return Err(HandlerFailure::Domain(cause)),
            HandlerResult::ExecutionDenied(cause) => return Err(HandlerFailure::Execution(cause)),
            HandlerResult::Cancelled => return Err(HandlerFailure::cancelled()),
            HandlerResult::DeadlineExceeded => return Err(HandlerFailure::deadline_exceeded()),
        };
        let inputs = match reader.body_inputs(&self.body, &self.input_bindings) {
            HandlerResult::Completed(inputs) => inputs,
            HandlerResult::DomainDenied(cause) => return Err(HandlerFailure::Domain(cause)),
            HandlerResult::ExecutionDenied(cause) => return Err(HandlerFailure::Execution(cause)),
            HandlerResult::Cancelled => return Err(HandlerFailure::cancelled()),
            HandlerResult::DeadlineExceeded => return Err(HandlerFailure::deadline_exceeded()),
        };
        match super::input_expectation::evaluate(&self.body, inputs.as_ref(), reader) {
            HandlerResult::Completed(()) => {}
            HandlerResult::DomainDenied(cause) => return Err(HandlerFailure::Domain(cause)),
            HandlerResult::ExecutionDenied(cause) => return Err(HandlerFailure::Execution(cause)),
            HandlerResult::Cancelled => return Err(HandlerFailure::cancelled()),
            HandlerResult::DeadlineExceeded => return Err(HandlerFailure::deadline_exceeded()),
        }
        let creation_disposition =
            match reader.body_creation_disposition(&self.body, inputs.as_ref(), &selections) {
                Ok(disposition) => disposition,
                Err(cause) => return Err(HandlerFailure::Execution(cause)),
            };
        let retirements =
            match reader.body_retirements(&self.body, &self.retirement_inputs, inputs.as_ref()) {
                HandlerResult::Completed(value) => value,
                HandlerResult::DomainDenied(cause) => return Err(HandlerFailure::Domain(cause)),
                HandlerResult::ExecutionDenied(cause) => {
                    return Err(HandlerFailure::Execution(cause))
                }
                HandlerResult::Cancelled => return Err(HandlerFailure::cancelled()),
                HandlerResult::DeadlineExceeded => return Err(HandlerFailure::deadline_exceeded()),
            };
        let values = match reader.body_values(&self.values) {
            Ok(values) => values,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        let path_writes = match reader.body_path_writes(&self.body) {
            Ok(targets) => targets,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        let path_links = match reader.body_path_links(&self.body) {
            Ok(anchors) => anchors,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        let principal_link = match reader.body_principal_link(&self.body) {
            Ok(target) => target,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        let admitted_at = match reader.body_admitted_at(&self.body) {
            Ok(admitted_at) => admitted_at,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        let children = match reader.body_child_custody(&self.body) {
            Ok(children) => children,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        let references = match reader.body_references(&self.body, inputs.as_ref()) {
            Ok(references) => references,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        let emission = match self
            .external_emission
            .as_ref()
            .map(|recipe| {
                reader.body_external_emission(std::sync::Arc::clone(recipe), input, values.as_ref())
            })
            .transpose()
        {
            Ok(emission) => emission,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        match reader.body_scope_target(&self.body) {
            Ok(target) => Ok(WorthQueryOperationBodyDecision::from_parts(
                OperationBodyDecisionParts {
                    target,
                    inputs,
                    sources,
                    selections,
                    emission,
                    values,
                    retirements,
                    path_writes,
                    path_links,
                    principal_link,
                    references,
                    creation_disposition,
                    children,
                    admitted_at,
                },
            )),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }

    fn build_candidate(
        &self,
        input: &Binding::Input,
        decision: Binding::Decision,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<(), HandlerFailure<Binding::Denial>> {
        self.build_body_candidate(decision, writer).into_result()?;
        self.emit_body_effect(input, writer).into_result()
    }
}

impl<Schema, Binding> OperationBodyHandler<Schema, Binding>
where
    Schema: ApplicationSchema,
    Binding: ApplicationMutationBinding<Schema>,
{
    /// Emits the body's ordinary effect, its payload derived from the exact
    /// typed operation input, after every body write is assembled.
    fn emit_body_effect(
        &self,
        input: &Binding::Input,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> HandlerResult<(), Binding::Denial> {
        let Some(recipe) = &self.effect_emission else {
            return HandlerResult::Completed(());
        };
        match writer.body_effect_emission(recipe, input) {
            Ok(()) => HandlerResult::Completed(()),
            Err(cause) => HandlerResult::ExecutionDenied(HandlerExecutionDenial::new(cause)),
        }
    }
}
