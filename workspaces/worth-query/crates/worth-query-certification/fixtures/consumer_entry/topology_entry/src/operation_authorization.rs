//! The topology fixture grants mutation rights on a body's explicitly linked editor.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::{fragment, *};

pub struct BodyEditor;
impl fragment::Relation for BodyEditor {
    const NAME: &'static str = "BodyEditor";
    type To = Principal;
    // A published output can live in a derived partition while its editor
    // remains in the committed model's principal partition.
    const CROSS_CONTEXT: ApplicationRelationCrossContextPolicy =
        ApplicationRelationCrossContextPolicy::AllowExplicit;
}
impl BodyEditor {
    pub fn reference<S: TopologySchemaBinding>() -> ApplicationRelationRef<S, Self, Body, Principal>
    {
        fragment::relation(TopologyRecords, Body, Self)
    }
}

struct EditBody;
struct BodyEditPolicy;
pub(crate) const MODEL_OWNER_IDENTITY: u64 = 1;
struct PublishTopologyOutput;
struct TopologyOutputPublication;
impl OperationRequiresAbility<PublishFinalPlanarOutput> for PublishTopologyOutput {}
impl OperationRequiresAbility<PreserveFinalPlanarOutput> for PublishTopologyOutput {}
impl OperationRequiresAbility<PublishAlternatePlanarOutput> for PublishTopologyOutput {}
impl<Operation> OperationRequiresAbility<Operation> for EditBody {}

pub(super) fn declare<S: TopologySchemaBinding>(
    schema: ApplicationSchemaDeclarationBuilder<S>,
) -> ApplicationSchemaDeclarationBuilder<S> {
    let ability = body_edit_ability();
    let schema = declare_body_editor_policy(schema);
    let schema = schema
        .operation_requires_ability(MutatePlanar::reference::<S>(), ability)
        .operation_requires_ability(EditPlanar::reference::<S>(), ability)
        .operation_requires_ability(AdjustPlanarSource::reference::<S>(), ability)
        .operation_requires_ability(AdjustInitialPlanar::reference::<S>(), ability)
        .operation_requires_ability(AdjustPriorCycle::reference::<S>(), ability)
        .operation_requires_ability(EditPlanarIslandCoupling::reference::<S>(), ability)
        .operation_requires_ability(ReplacePlanarVertex::reference::<S>(), ability);
    let schema = declare_output_publication(schema);
    if S::ESCAPING_PLANAR_OUTPUT {
        schema.operation_requires_ability(EscapePlanar::reference::<S>(), ability)
    } else {
        schema
    }
}

fn body_edit_ability<S>() -> ApplicationAbilityRef<S, EditBody, Body> {
    ApplicationAbilityRef::from_schema_identifiers("EditBody", "Body")
}

pub(crate) fn require_body_editor<S, Operation, Input>(
    schema: ApplicationSchemaDeclarationBuilder<S>,
    operation: ApplicationOperationRef<S, Operation, Input>,
) -> ApplicationSchemaDeclarationBuilder<S> {
    schema.operation_requires_ability(operation, body_edit_ability())
}

pub(crate) fn declare_body_editor_policy<S: TopologySchemaBinding>(
    schema: ApplicationSchemaDeclarationBuilder<S>,
) -> ApplicationSchemaDeclarationBuilder<S> {
    let ability = body_edit_ability();
    let policy =
        ApplicationPolicyRef::<S, BodyEditPolicy>::from_schema_identifier("BodyEditPolicy");
    let editor = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference::<S>())
        .reverse(BodyEditor::reference::<S>())
        .allow(Body::reference::<S>());
    schema
        .policy(policy)
        .ability(ability)
        .ability_policy(ability, policy, [editor])
}

// Derived publication can consume a body created in the same candidate.
// The model owner's installed principal is available in the committed snapshot.
fn declare_output_publication<S: TopologySchemaBinding>(
    schema: ApplicationSchemaDeclarationBuilder<S>,
) -> ApplicationSchemaDeclarationBuilder<S> {
    let ability =
        ApplicationAbilityRef::<S, PublishTopologyOutput, Principal>::from_schema_identifiers(
            "PublishTopologyOutput",
            "Principal",
        );
    let policy = ApplicationPolicyRef::<S, TopologyOutputPublication>::from_schema_identifier(
        "TopologyOutputPublication",
    );
    let owner = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference::<S>())
        .where_equal(
            select_field::<_, _, _, u64, _, _>(
                PrincipalRecords,
                super::Principal,
                PrincipalFacts,
                "PrincipalIdentity",
            ),
            ApplicationEncodedScalarValue::<U64ApplicationValueBinding>::try_new(
                MODEL_OWNER_IDENTITY,
            )
            .unwrap(),
        )
        .expect("the fixture declares its native model owner")
        .allow(Principal::reference::<S>());
    schema
        .policy(policy)
        .ability(ability)
        .ability_policy(ability, policy, [owner])
        .operation_requires_ability(PublishFinalPlanarOutput::reference::<S>(), ability)
        .operation_requires_ability(PreserveFinalPlanarOutput::reference::<S>(), ability)
        .operation_requires_ability(PublishAlternatePlanarOutput::reference::<S>(), ability)
}
