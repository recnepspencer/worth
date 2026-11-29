use super::*;
use worth_query_decl::facade::{worth_query_ability, worth_query_policy};

worth_query_policy!(RecordEdits in Schema);
worth_query_ability!(EditRecord scoped_to Record, in Schema);
impl
    worth_query_declaration::facade::application_schema::OperationRequiresAbility<
        authoring::Transition,
    > for EditRecord
{
}
impl
    worth_query_declaration::facade::application_schema::OperationRequiresAbility<
        retirement::RetireRecord,
    > for EditRecord
{
}
impl
    worth_query_declaration::facade::application_schema::OperationRequiresAbility<
        restore_first::RestoreFirst,
    > for EditRecord
{
}
impl worth_query_declaration::facade::application_schema::OperationRequiresAbility<sparse::Edit>
    for EditRecord
{
}
impl
    worth_query_declaration::facade::application_schema::OperationRequiresAbility<
        retired_fields::retire::Retire,
    > for EditRecord
{
}
impl
    worth_query_declaration::facade::application_schema::OperationRequiresAbility<
        retired_fields::restore::Restore,
    > for EditRecord
{
}

pub(crate) fn may_edit() -> ApplicationRelationRef<Schema, MayEditRecord, Principal, Record> {
    relation(PatternModel, Principal, MayEditRecord)
}
pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let ability = EditRecord::reference();
    let policy = RecordEdits::reference();
    let path = ApplicationAuthorizationPathBuilder::from_principal(entity(PatternModel, Principal))
        .forward(may_edit())
        .allow(Record::reference());
    schema
        .policy(policy)
        .ability(ability)
        .ability_policy(ability, policy, [path])
        .operation_requires_ability(authoring::Transition::reference(), ability)
        .operation_requires_ability(retirement::RetireRecord::reference(), ability)
        .operation_requires_ability(restore_first::RestoreFirst::reference(), ability)
        .operation_requires_ability(sparse::Edit::reference(), ability)
        .operation_requires_ability(retired_fields::retire::Retire::reference(), ability)
        .operation_requires_ability(retired_fields::restore::Restore::reference(), ability)
}
