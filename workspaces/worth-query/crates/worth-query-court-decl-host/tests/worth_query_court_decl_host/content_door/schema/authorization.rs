//! The fixture principal can edit the record granted by its installed policy.
use super::*;

worth_query_policy!(ContentEdits in Schema);
worth_query_ability!(EditContent scoped_to Record, in Schema);
impl
    worth_query_declaration::facade::application_schema::OperationRequiresAbility<operation::Change>
    for EditContent
{
}
impl
    worth_query_declaration::facade::application_schema::OperationRequiresAbility<
        revision::ReviseSamples,
    > for EditContent
{
}
impl
    worth_query_declaration::facade::application_schema::OperationRequiresAbility<
        created_content::Create,
    > for EditContent
{
}
impl
    worth_query_declaration::facade::application_schema::OperationRequiresAbility<
        source::expectation::ReadSource,
    > for EditContent
{
}
impl
    worth_query_declaration::facade::application_schema::OperationRequiresAbility<
        source::optional_aspect::operation::EditOptionalSamples,
    > for EditContent
{
}

pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let path = ApplicationAuthorizationPathBuilder::from_principal(entity(ContentModel, Principal))
        .forward(MayEditRecord::reference())
        .allow(Record::reference());
    schema
        .policy(ContentEdits::reference())
        .ability(EditContent::reference())
        .ability_policy(EditContent::reference(), ContentEdits::reference(), [path])
        .operation_requires_ability(operation::Change::reference(), EditContent::reference())
        .operation_requires_ability(
            revision::ReviseSamples::reference(),
            EditContent::reference(),
        )
        .operation_requires_ability(
            created_content::Create::reference(),
            EditContent::reference(),
        )
        .operation_requires_ability(
            source::expectation::ReadSource::reference(),
            EditContent::reference(),
        )
        .operation_requires_ability(
            source::optional_aspect::operation::EditOptionalSamples::reference(),
            EditContent::reference(),
        )
}
