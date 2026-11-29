//! Authorized scope for the on-device operator in the naming courts.
use super::*;
use worth_query_decl::facade::application_schema::fragment::{relation, Relation};

pub struct ModelEditor;
impl Relation for ModelEditor {
    const NAME: &'static str = "ModelEditor";
    type To = Principal;
}

pub struct MemberEditor;
impl Relation for MemberEditor {
    const NAME: &'static str = "MemberEditor";
    type To = Principal;
}

struct NamingPolicy;
struct EditModel;
struct EditMember;

worth_query_operation_requires!(edit::model::PatchModel => [EditModel]);
worth_query_operation_requires!(delete::DeleteMember => [EditModel]);
worth_query_operation_requires!(probe::ProbeNames => [EditModel]);
worth_query_operation_requires!(refusals::CreateMember => [EditModel]);
worth_query_operation_requires!(outputs::sculpt::Sculpt => [EditModel]);
worth_query_operation_requires!(stored::HoldName => [EditModel]);
worth_query_operation_requires!(retarget::RetargetMember => [EditModel]);
worth_query_operation_requires!(coupled::producer::shape::Shape => [EditModel]);
worth_query_operation_requires!(coupled::producer::initial::Operation => [EditModel]);
worth_query_operation_requires!(coupled::producer::preserve::Operation => [EditModel]);
worth_query_operation_requires!(coupled::producer::successor::Stir => [EditModel]);
worth_query_operation_requires!(coupled::producer::successor::root::initial::Operation => [EditModel]);
worth_query_operation_requires!(coupled::producer::successor::root::preserve::Operation => [EditModel]);
worth_query_operation_requires!(coupled::producer::successor::child::initial::Operation => [EditModel]);
worth_query_operation_requires!(coupled::producer::successor::child::preserve::Operation => [EditModel]);
worth_query_operation_requires!(edit::member::PatchMember => [EditMember]);
worth_query_operation_requires!(groups::source_currentness::ObserveGroupedOp => [EditMember]);

pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let policy =
        ApplicationPolicyRef::<Schema, NamingPolicy>::from_schema_identifier("NamingPolicy");
    let model = Model::reference();
    let member = Member::reference();
    let edit_model = ApplicationAbilityRef::<Schema, EditModel, Model>::from_schema_identifiers(
        "EditModel",
        model.name(),
    );
    let edit_member = ApplicationAbilityRef::<Schema, EditMember, Member>::from_schema_identifiers(
        "EditMember",
        member.name(),
    );
    let principal = Principal::reference();
    let model_path = || {
        ApplicationAuthorizationPathBuilder::from_principal(principal).reverse(relation(
            Storage,
            Model,
            ModelEditor,
        ))
    };
    let direct = ApplicationAuthorizationPathBuilder::from_principal(principal)
        .reverse(relation(Storage, Member, MemberEditor))
        .allow(member);
    let owned = model_path().forward(ModelMember::reference()).allow(member);
    schema
        .policy(policy)
        .ability(edit_model)
        .ability(edit_member)
        .ability_policy(edit_model, policy, [model_path().allow(model)])
        .ability_policy(edit_member, policy, [direct, owned])
        .operation_requires_ability(edit::model::PatchModel::reference(), edit_model)
        .operation_requires_ability(delete::DeleteMember::reference(), edit_model)
        .operation_requires_ability(probe::ProbeNames::reference(), edit_model)
        .operation_requires_ability(refusals::CreateMember::reference(), edit_model)
        .operation_requires_ability(outputs::sculpt::Sculpt::reference(), edit_model)
        .operation_requires_ability(stored::HoldName::reference(), edit_model)
        .operation_requires_ability(retarget::RetargetMember::reference(), edit_model)
        .operation_requires_ability(coupled::producer::shape::Shape::reference(), edit_model)
        .operation_requires_ability(
            coupled::producer::initial::Operation::reference(),
            edit_model,
        )
        .operation_requires_ability(
            coupled::producer::preserve::Operation::reference(),
            edit_model,
        )
        .operation_requires_ability(coupled::producer::successor::Stir::reference(), edit_model)
        .operation_requires_ability(
            coupled::producer::successor::root::initial::Operation::reference(),
            edit_model,
        )
        .operation_requires_ability(
            coupled::producer::successor::root::preserve::Operation::reference(),
            edit_model,
        )
        .operation_requires_ability(
            coupled::producer::successor::child::initial::Operation::reference(),
            edit_model,
        )
        .operation_requires_ability(
            coupled::producer::successor::child::preserve::Operation::reference(),
            edit_model,
        )
        .operation_requires_ability(edit::member::PatchMember::reference(), edit_member)
        .operation_requires_ability(
            groups::source_currentness::ObserveGroupedOp::reference(),
            edit_member,
        )
}

pub(super) fn grant(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
    models: &[&str],
    members: &[(&str, u64)],
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let principal = || WorthQueryApplicationEntityKey::new("operator").unwrap();
    for model in models {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            relation(Storage, Model, ModelEditor),
            format!("model-editor:{model}"),
            WorthQueryApplicationEntityKey::new(*model).unwrap(),
            principal(),
        ))?;
    }
    for (member, _) in members {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            relation(Storage, Member, MemberEditor),
            format!("member-editor:{member}"),
            WorthQueryApplicationEntityKey::new(*member).unwrap(),
            principal(),
        ))?;
    }
    Ok(())
}
