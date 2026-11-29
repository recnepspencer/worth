//! Numeric fixture mutations require an authenticated fixture principal.
use super::{NumericSchema, Principal};
use crate::facade::certification::application_graph::correction::model as numeric;
use worth_query_host::facade::declaration::{
    application_operation::ApplicationMutationBinding, application_schema::*,
};

struct MutateNumericModel;
struct NumericMutationPolicy;

impl<Operation> OperationRequiresAbility<Operation> for MutateNumericModel {}

pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<NumericSchema>,
) -> ApplicationSchemaDeclarationBuilder<NumericSchema> {
    let ability = ApplicationAbilityRef::from_schema_identifiers("MutateNumericModel", "Principal");
    let policy = ApplicationPolicyRef::<_, NumericMutationPolicy>::from_schema_identifier(
        "NumericMutationPolicy",
    );
    let actor = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
        .allow(Principal::reference());
    let schema = schema
        .policy(policy)
        .ability(ability)
        .ability_policy(ability, policy, [actor]);

    // Capability-governed adoption and inspection declare their own contracts.
    let schema = require::<numeric::write_admission::Binding>(schema, ability);
    let schema = require::<numeric::other_edit::OtherBinding>(schema, ability);
    let schema = require::<numeric::principal_status::Binding>(schema, ability);
    let schema = require::<numeric::edit::EditBinding>(schema, ability);
    let schema = require::<numeric::operand_edit::OperandBinding>(schema, ability);
    let schema = require::<numeric::calculation::Binding>(schema, ability);
    let schema = require::<numeric::deferred_completion::reciprocal::Binding>(schema, ability);
    let schema = require::<numeric::composite_definition_model::Binding>(schema, ability);
    let schema = schema.operation_requires_ability(
        numeric::composite_definition_model::Tick::reference(),
        ability,
    );
    let schema = require::<numeric::aspect_input::authoring::Binding>(schema, ability);
    let schema = require::<numeric::aspect_input::calculation::Binding>(schema, ability);
    let schema = require::<numeric::scalar_input::authoring::Binding>(schema, ability);
    let schema = require::<numeric::scalar_input::calculation::Binding>(schema, ability);
    let schema = require::<numeric::observed_clone::Binding>(schema, ability);
    let schema = require::<numeric::adjacency_link::Binding>(schema, ability);
    let schema = require::<numeric::authored_identity_model::CreateBinding>(schema, ability);
    let schema = require::<numeric::authored_identity_model::RetireBinding>(schema, ability);
    let schema = require::<numeric::authored_identity_model::RestoreBinding>(schema, ability);
    let schema = require::<numeric::authored_identity_reference::Binding>(schema, ability);
    let schema = require::<numeric::source_output_model::IssueBinding>(schema, ability);
    let schema = require::<numeric::source_output_model::RecordBinding>(schema, ability);
    let schema = require::<numeric::source_output_model::RetireBinding>(schema, ability);
    let schema = require::<numeric::compensation_movement::CreditBinding>(schema, ability);
    let schema = require::<numeric::compensation_movement::DebitBinding>(schema, ability);
    let schema = require::<numeric::causal_inspection::distinct_subjects::grant_status::Binding>(
        schema, ability,
    );
    let schema = require::<numeric::causal_inspection::output_equivalence::calculation::Binding>(
        schema, ability,
    );
    require::<numeric::causal_inspection::retired_outputs::calculation::Binding>(schema, ability)
}

fn require<Binding: ApplicationMutationBinding<NumericSchema>>(
    schema: ApplicationSchemaDeclarationBuilder<NumericSchema>,
    ability: ApplicationAbilityRef<NumericSchema, MutateNumericModel, Principal>,
) -> ApplicationSchemaDeclarationBuilder<NumericSchema> {
    schema.operation_requires_ability(ApplicationOperationRef::<NumericSchema, Binding::Operation, Binding::Input>::from_declaration(), ability)
}
