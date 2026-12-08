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
pub(super) struct EditModel;
struct EditMember;

pub(super) fn replay_fixture_ability(
) -> worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion<
    Schema,
    NamingContext,
    EditModel,
    impl worth_query_decl::facade::application_schema::fragment::RecordSelection<
        Entity = Model,
        Value = String,
    >,
> {
    worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion::new(
        NamingContext,
        ApplicationAbilityRef::from_schema_identifiers("EditModel", Model::reference().name()),
        ModelFactsRow::COL.modelkey,
        "a".into(),
    )
}

pub(super) struct NamingContext;

impl ApplicationBindingContext<Schema> for NamingContext {
    type PrincipalBinding = Actor;
    type Mapping = Mapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type IdempotencyKey = String;
    type DenialBinding = edit::DenialBinding;
    const IDEMPOTENCY_IDENTITY: &'static str = "persistent-naming.sculpt-key.v1";

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        Schema,
        Actor,
        Mapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        Actor::reference()
    }
}

impl worth_query_decl::facade::application_schema::OperationRequiresAbility<edit::model::PatchModel>
    for EditModel
{
}
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<delete::DeleteMember>
    for EditModel
{
}
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<probe::ProbeNames>
    for EditModel
{
}
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<refusals::CreateMember>
    for EditModel
{
}
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<outputs::sculpt::Sculpt>
    for EditModel
{
}
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<stored::HoldName>
    for EditModel
{
}
impl
    worth_query_decl::facade::application_schema::OperationRequiresAbility<retarget::RetargetMember>
    for EditModel
{
}
impl
    worth_query_decl::facade::application_schema::OperationRequiresAbility<
        coupled::producer::shape::Shape,
    > for EditModel
{
}
impl
    worth_query_decl::facade::application_schema::OperationRequiresAbility<
        coupled::producer::initial::Operation,
    > for EditModel
{
}
impl
    worth_query_decl::facade::application_schema::OperationRequiresAbility<
        coupled::producer::preserve::Operation,
    > for EditModel
{
}
impl
    worth_query_decl::facade::application_schema::OperationRequiresAbility<
        coupled::producer::successor::Stir,
    > for EditModel
{
}
impl
    worth_query_decl::facade::application_schema::OperationRequiresAbility<
        coupled::producer::successor::root::initial::Operation,
    > for EditModel
{
}
impl
    worth_query_decl::facade::application_schema::OperationRequiresAbility<
        coupled::producer::successor::root::preserve::Operation,
    > for EditModel
{
}
impl
    worth_query_decl::facade::application_schema::OperationRequiresAbility<
        coupled::producer::successor::child::initial::Operation,
    > for EditModel
{
}
impl
    worth_query_decl::facade::application_schema::OperationRequiresAbility<
        coupled::producer::successor::child::preserve::Operation,
    > for EditModel
{
}
impl
    worth_query_decl::facade::application_schema::OperationRequiresAbility<
        coupled::producer::anchored::Touch,
    > for EditModel
{
}
impl
    worth_query_decl::facade::application_schema::OperationRequiresAbility<
        coupled::producer::anchored::phases::initial::Operation,
    > for EditModel
{
}
impl
    worth_query_decl::facade::application_schema::OperationRequiresAbility<
        coupled::producer::anchored::phases::preserve::Operation,
    > for EditModel
{
}
impl
    worth_query_decl::facade::application_schema::OperationRequiresAbility<
        edit::member::PatchMember,
    > for EditMember
{
}
impl
    worth_query_decl::facade::application_schema::OperationRequiresAbility<
        groups::source_currentness::ObserveGroupedOp,
    > for EditMember
{
}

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
    let schema = schema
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
        );
    // Only the anchored world declares the anchored operations.
    if !coupled::producer::anchored::installing() {
        return schema;
    }
    use coupled::producer::anchored::{phases, Touch};
    schema
        .operation_requires_ability(Touch::reference(), edit_model)
        .operation_requires_ability(phases::initial::Operation::reference(), edit_model)
        .operation_requires_ability(phases::preserve::Operation::reference(), edit_model)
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
