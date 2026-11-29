pub use super::super::schema::*;
pub use super::declaration::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_decl::facade::worth_query_mutation_binding;
pub use worth_query_decl::facade::{application_operation::*, application_schema::*};

pub fn resource(input: &ActorLifecycleInput) -> String {
    input.identity.clone()
}
worth_query_mutation_binding!(
    pub ActorLifecycleBinding for ActorLifecycleInput, schema DocumentRetentionSchema,
    identity "worth.query.certification.actor-lifecycle-binding.v1", input ActorLifecycleInputBinding,
    operation ActorLifecycle, result ActorLifecycleChangedBinding,
    idempotency u64, identity "worth.query.certification.actor-lifecycle-command.v1",
    decision super::handler::Targets, denial ActorLifecycleDenialBinding,
    handler identity "worth.query.certification.actor-lifecycle-handler.v1",
    program required,
    workflow_requirements ApplicationWorkflowExecutionRequirements::not_applicable(),
    outputs NoApplicationMutationOutputs,
    principal DocumentPrincipalBinding, mapping ExternalMapping, principal_entity Principal,
        principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope DocumentIdentityField,
    field select_field::<_, _, _, String, _, _>(RetentionModel, Document, DocumentFacts, "DocumentIdentityField"), value resource,
);
#[derive(Clone)]
pub struct ActorLifecycleIntent {
    pub input: ActorLifecycleInput,
}
impl ApplicationMutationIntent<DocumentRetentionSchema> for ActorLifecycleIntent {
    type Binding = ActorLifecycleBinding;
    fn input(&self) -> &ActorLifecycleInput {
        &self.input
    }
    fn scope_binding(
        &self,
    ) -> <ActorLifecycleBinding as ApplicationMutationBinding<DocumentRetentionSchema>>::ScopeBinding
    {
        ApplicationMutationFieldScope::new(
            select_field::<_, _, _, String, _, _>(
                RetentionModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            self.input.identity.clone(),
        )
    }
}
