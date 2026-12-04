//! Typed values in an operation body, distinct from its derived effect ceiling.

mod admission_time;
mod builder;
mod expression;
mod record_authoring;
mod value;
pub use expression::ApplicationOperationBodyExpression;
pub use value::{
    ApplicationOperationBodyEvaluationSnapshot, ApplicationOperationBodyValue,
    ApplicationOperationBodyValueProgram, ApplicationOperationBodyValueSnapshot,
};
mod effect_emission;
mod emission;
pub(crate) use effect_emission::validate_effect_emission;
pub use effect_emission::{
    ApplicationOperationBodyEffectEmission, ApplicationOperationBodyEffectPayload,
    ApplicationOperationBodyEffectRecipe,
};
pub use emission::{
    ApplicationOperationBodyExternalEffectRecipe, ApplicationOperationBodyExternalEmission,
    ApplicationOperationBodyExternalPayloadSource,
};
mod creation_path;
mod peer_creation;
mod peer_validation;
pub use creation_path::ApplicationOperationBodyCreationPathLink;
mod child_creation;
mod child_validation;
mod classified_capture;
mod created_field;
mod creation;
mod creation_link;
mod creation_link_validation;
mod creation_replacement;
mod creation_reuse;
mod initialization;
pub use child_creation::{
    ApplicationOperationBodyChildCreation, ApplicationOperationBodyChildCreationBuilder,
};
mod enrollment;
pub use enrollment::ApplicationOperationBodyEnrollment;
mod output;
mod output_validation;
mod path_input;
mod path_source;
mod path_value;
mod reference_input;
pub use path_input::ApplicationOperationBodyPathInputExpectation;
pub use path_value::ApplicationOperationBodyPathValueAssignment;
pub use reference_input::{
    ApplicationOperationBodyReferenceInput, ApplicationOperationBodyReferenceInputMode,
};
mod present_source;
mod related_source;
mod retirement;
pub use created_field::ApplicationOperationBodyCaptureRole;
pub use path_source::ApplicationOperationBodyPathFieldSource;
pub use related_source::ApplicationOperationBodyRelatedFieldSource;
pub use retirement::ApplicationOperationBodyOwnedSelectionRetirement;
mod principal;
mod principal_validation;
mod signing;
mod signing_evidence;
pub use signing_evidence::{ApplicationSigningEvidenceRef, ApplicationSigningEvidenceSource};
mod signing_lifecycle;
mod signing_validation;
pub use signing::ApplicationOperationBodySigningSpec;
pub use signing_lifecycle::ApplicationOperationBodySigningLifecycleSpec;
mod program;
mod requirement;
mod scope_field;
mod source_validation;
mod succession;
pub use succession::{
    ApplicationOperationBodySuccession, ApplicationOperationBodySuccessionOutputMatch,
};
mod typed_builder;
mod typed_input;
pub use typed_builder::{
    TypedApplicationOperationBodyBuilder, TypedApplicationOperationBodyCreationBuilder,
};
pub use typed_input::{ApplicationBodyRelationKey, InputMember};
mod validation;

pub use builder::ApplicationOperationBodyBuilder;
pub use creation::ApplicationOperationBodyCreationBuilder;
pub use creation_link::{
    ApplicationOperationBodyCreationLink, ApplicationOperationBodyCreationLinkDirection,
    ApplicationOperationBodyCreationLinkPosture, ApplicationOperationBodyCreationLinkSource,
};
pub use output::{ApplicationOperationBodyOutput, ApplicationOperationBodyOutputTarget};
pub use program::{
    ApplicationOperationBodyCreatedField, ApplicationOperationBodyCreation,
    ApplicationOperationBodyProgram, ApplicationOperationBodyScopeField,
};
pub use requirement::{
    ApplicationOperationBodyRequirement, ApplicationOperationBodyRequirementDenial,
    ApplicationOperationBodyRequirementDirection, ApplicationOperationBodyRequirementExpression,
    ApplicationOperationBodyRequirementOperand, ApplicationOperationBodyRequirementOperands,
    ApplicationOperationBodyRequirementProgram, ApplicationOperationBodyRequirementSource,
};
pub(crate) use validation::validate_operation_bodies;

use std::marker::PhantomData;

use crate::application_schema::ApplicationValueEncodeDenial;

/// Completed authored meaning. Construction validates all typed literal values.
pub struct ApplicationOperationBody<Schema, Operation, Input> {
    pub(super) program: ApplicationOperationBodyProgram,
    pub(super) external_emission_recipe: Option<ApplicationOperationBodyExternalEffectRecipe>,
    pub(super) effect_emission_recipe: Option<ApplicationOperationBodyEffectRecipe>,
    pub(super) marker: PhantomData<fn(Input) -> (Schema, Operation)>,
}

/// A body must be complete and unambiguous before schema registration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ApplicationOperationBodyAuthoringDenial {
    Value(ApplicationValueEncodeDenial),
    InvalidRecordField {
        field: crate::application_schema::ApplicationFieldBindingLocus,
    },
    RecordField(crate::application_schema::fragment::FieldEncodeRefusal),
    Empty,
    MultipleScopeEntities,
    DuplicateAssignment,
    DuplicateAttachment,
    InvalidInputMember,
    InvalidCreationKey,
    IncompatibleSourceBinding,
    InvalidSigningPurpose,
    UnclassifiedSignedCapture,
    InvalidSigningLifecycle,
    ForeignSourceEntity,
    IncompatibleOutput,
    InvalidCreationLink,
    /// A created entity cannot link to itself through a relation declaring `self_edges = false`.
    ForbiddenSelfEdge,
    InvalidWorkflowEnrollment,
    InvalidWorkflowSuccession,
    InvalidSelectionRetirement,
    InvalidScopeDeletion,
    InvalidReferenceReplacement,
    /// A conditional exact-edge toggle needs a readable identity, a bool input and no other claim on its relation.
    InvalidReferenceToggle,
    Requirement(ApplicationOperationBodyRequirementDenial),
}

impl From<ApplicationOperationBodyRequirementDenial> for ApplicationOperationBodyAuthoringDenial {
    fn from(value: ApplicationOperationBodyRequirementDenial) -> Self {
        Self::Requirement(value)
    }
}
impl From<worth_foundational::expression_api::ExpressionDenial>
    for ApplicationOperationBodyAuthoringDenial
{
    fn from(value: worth_foundational::expression_api::ExpressionDenial) -> Self {
        Self::Requirement(ApplicationOperationBodyRequirementDenial::Expression(value))
    }
}

impl std::fmt::Display for ApplicationOperationBodyAuthoringDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "operation body authoring denied: {self:?}")
    }
}

impl std::error::Error for ApplicationOperationBodyAuthoringDenial {}

impl From<ApplicationValueEncodeDenial> for ApplicationOperationBodyAuthoringDenial {
    fn from(value: ApplicationValueEncodeDenial) -> Self {
        Self::Value(value)
    }
}
