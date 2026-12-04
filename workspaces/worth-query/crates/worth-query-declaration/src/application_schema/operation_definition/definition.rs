use crate::portable_identity::WorthQueryPortableTypeIdentity;
use std::marker::PhantomData;

use crate::application_aftermath::AssociatedAftermathContract;

use super::contract_slots::DeclaredExternalEffectSlot;

/// One operation declaration with every statically knowable singleton contract
/// selected exactly once.
///
/// Values are created only by a completed
/// [`ApplicationOperationDefinitionBuilder`](super::ApplicationOperationDefinitionBuilder).
/// This makes absence explicit and makes duplicate external-effect or aftermath
/// selection unrepresentable on the ordinary authoring path.
pub struct ApplicationOperationDefinition<Schema, Operation, Input> {
    pub(super) operation: &'static str,
    pub(super) input_type: WorthQueryPortableTypeIdentity,
    pub(super) external_effect: Option<DeclaredExternalEffectSlot>,
    pub(super) aftermath: Option<AssociatedAftermathContract>,
    pub(super) body: Option<super::ApplicationOperationBodyProgram>,
    pub(super) external_emission_recipe:
        Option<super::ApplicationOperationBodyExternalEffectRecipe>,
    pub(super) effect_emission_recipe: Option<super::ApplicationOperationBodyEffectRecipe>,
    pub(super) marker: PhantomData<fn(Input) -> (Schema, Operation)>,
}

impl<Schema, Operation, Input> std::fmt::Debug
    for ApplicationOperationDefinition<Schema, Operation, Input>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ApplicationOperationDefinition")
            .field("operation", &self.operation)
            .field("input_type", &self.input_type)
            .field("has_external_effect", &self.external_effect.is_some())
            .field("has_aftermath", &self.aftermath.is_some())
            .field("body", &self.body)
            .finish()
    }
}

impl<Schema, Operation, Input> ApplicationOperationDefinition<Schema, Operation, Input> {
    /// Attaches executable value meaning once to this exact operation type.
    pub fn with_body(
        mut self,
        body: super::ApplicationOperationBody<Schema, Operation, Input>,
    ) -> Result<Self, super::ApplicationOperationBodyAuthoringDenial> {
        if self.body.is_some() {
            return Err(super::ApplicationOperationBodyAuthoringDenial::DuplicateAttachment);
        }
        self.body = Some(body.program);
        self.external_emission_recipe = body.external_emission_recipe;
        self.effect_emission_recipe = body.effect_emission_recipe;
        Ok(self)
    }
}

impl<Schema, Operation, Input> From<ApplicationOperationDefinition<Schema, Operation, Input>>
    for Result<
        ApplicationOperationDefinition<Schema, Operation, Input>,
        super::ApplicationOperationBodyAuthoringDenial,
    >
{
    fn from(definition: ApplicationOperationDefinition<Schema, Operation, Input>) -> Self {
        Ok(definition)
    }
}
