//! The topology fixture grants mutation rights on a body's explicitly linked editor.
use super::*;
use worth_query_decl::facade::application_schema::{fragment, *};

pub struct BodyEditor;
impl fragment::Relation for BodyEditor {
    const NAME: &'static str = "BodyEditor";
    type To = Principal;
}
impl BodyEditor {
    pub fn reference<S: TopologySchemaBinding>() -> ApplicationRelationRef<S, Self, Body, Principal>
    {
        fragment::relation(TopologyRecords, Body, Self)
    }
}

struct EditBody;
struct BodyEditPolicy;
impl<Operation> OperationRequiresAbility<Operation> for EditBody {}

pub(super) fn declare<S: TopologySchemaBinding>(
    schema: ApplicationSchemaDeclarationBuilder<S>,
) -> ApplicationSchemaDeclarationBuilder<S> {
    let ability =
        ApplicationAbilityRef::<S, EditBody, Body>::from_schema_identifiers("EditBody", "Body");
    let policy =
        ApplicationPolicyRef::<S, BodyEditPolicy>::from_schema_identifier("BodyEditPolicy");
    let editor = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference::<S>())
        .reverse(BodyEditor::reference::<S>())
        .allow(Body::reference::<S>());
    let schema = schema
        .policy(policy)
        .ability(ability)
        .ability_policy(ability, policy, [editor])
        .operation_requires_ability(MutatePlanar::reference::<S>(), ability)
        .operation_requires_ability(EditPlanar::reference::<S>(), ability)
        .operation_requires_ability(AdjustPlanarSource::reference::<S>(), ability)
        .operation_requires_ability(AdjustInitialPlanar::reference::<S>(), ability)
        .operation_requires_ability(AdjustPriorCycle::reference::<S>(), ability)
        .operation_requires_ability(EditPlanarIslandCoupling::reference::<S>(), ability)
        .operation_requires_ability(ReplacePlanarVertex::reference::<S>(), ability)
        .operation_requires_ability(PublishFinalPlanarOutput::reference::<S>(), ability)
        .operation_requires_ability(PreserveFinalPlanarOutput::reference::<S>(), ability)
        .operation_requires_ability(PublishAlternatePlanarOutput::reference::<S>(), ability);
    if S::ESCAPING_PLANAR_OUTPUT {
        schema.operation_requires_ability(EscapePlanar::reference::<S>(), ability)
    } else {
        schema
    }
}
