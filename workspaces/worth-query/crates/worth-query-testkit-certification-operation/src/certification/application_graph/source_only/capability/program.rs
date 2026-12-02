pub use super::grants::*;
#[path = "program/branch_authorization.rs"]
mod branch_authorization;
pub(super) use branch_authorization::declare_branch_governance;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_host::facade::{
    declaration::application_operation::*, declaration::application_program::*,
};
pub struct Program;
pub struct Feature;
pub struct Completion;
impl ApplicationFeature<CapabilitySchema> for Feature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "capability-retention.feature";
}
impl ApplicationActionDelivery<CapabilitySchema, SetRetentionBinding> for Completion {
    type Mode = ApplicationSourceCompletion;
    const IDENTITY: &'static str = "capability-retention.completion";
}
pub type Action = ApplicationActionReference<
    CapabilitySchema,
    ApplicationRootComposition,
    Feature,
    SetRetentionBinding,
    Completion,
>;
impl ApplicationProgramDefinition<CapabilitySchema> for Program {
    type Contributions = (CapabilityContribution,);
    type Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>;
    type Rules = ApplicationRuleLeaf;
    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("capability-retention.program");
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<CapabilitySchema, Feature>()
            .action::<SetRetentionBinding, Completion>()
            .finish_action()
            .native_action::<super::workflow::actor_binding::ActorBinding>()
            .finish_action()
            .native_action::<super::workflow::bindings::GuardedBinding>()
            .finish_action()
            .native_action::<super::workflow::bindings::ControlBinding>()
            .finish_action()
            .native_action::<super::workflow::bindings::StartBinding>()
            .finish_action()
            .native_action::<super::workflow::bindings::AdvanceBinding>()
            .finish_action()
            .native_action::<super::resources::lifecycle::Binding>()
            .finish_action()
            .native_action::<super::resources::grant_status::Binding>()
            .finish_action()
            .operation::<RevokeGrant>()
            .finish()]
    }
}
#[derive(Clone)]
pub struct Original {
    pub input: SetRetentionInput,
}
impl ApplicationMutationIntent<CapabilitySchema> for Original {
    type Binding = SetRetentionBinding;
    fn input(&self) -> &SetRetentionInput {
        &self.input
    }
    fn scope_binding(
        &self,
    ) -> <SetRetentionBinding as ApplicationMutationBinding<CapabilitySchema>>::ScopeBinding {
        <SetRetentionBinding as ApplicationMutationBinding<CapabilitySchema>>::ScopeBinding::new(
            select_field::<_, _, _, String, _, _>(
                CapabilityModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            self.input.identity.clone(),
        )
    }
}
