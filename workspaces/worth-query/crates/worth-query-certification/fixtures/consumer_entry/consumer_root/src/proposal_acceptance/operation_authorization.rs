//! Registry and model membership authorize proposal maintenance and attempt custody.
use super::{
    attempts::{claim::RegisterAttempt, recording::SaveResult},
    creation::Create,
    recording::Record,
    revision::Revise,
    schema::{Model, Principal, ProposalRecords, Registry, Schema},
};
use worth_query_decl::facade::{
    application_schema::{fragment, *},
    worth_query_ability, worth_query_policy,
};

pub struct RegistryCreator;
impl fragment::Relation for RegistryCreator {
    const NAME: &'static str = "RegistryCreator";
    type To = Principal;
}
impl RegistryCreator {
    pub(super) fn reference() -> ApplicationRelationRef<Schema, Self, Registry, Principal> {
        fragment::relation(ProposalRecords, Registry, Self)
    }
}

pub struct ModelParticipant;
impl fragment::Relation for ModelParticipant {
    const NAME: &'static str = "ModelParticipant";
    type To = Principal;
}
impl ModelParticipant {
    pub(super) fn reference() -> ApplicationRelationRef<Schema, Self, Model, Principal> {
        fragment::relation(ProposalRecords, Model, Self)
    }
}

worth_query_policy!(ProposalParticipation in Schema);
worth_query_ability!(CreateModel scoped_to Registry, in Schema);
worth_query_ability!(MaintainProposal scoped_to Model, in Schema);
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<Create>
    for CreateModel
{
}
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<Record>
    for MaintainProposal
{
}
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<Revise>
    for MaintainProposal
{
}
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<RegisterAttempt>
    for MaintainProposal
{
}
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<SaveResult>
    for MaintainProposal
{
}

pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let policy = ProposalParticipation::reference();
    let create = CreateModel::reference();
    let maintain = MaintainProposal::reference();
    schema
        .policy(policy)
        .ability(create)
        .ability(maintain)
        .ability_policy(
            create,
            policy,
            [
                ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
                    .reverse(RegistryCreator::reference())
                    .allow(Registry::reference()),
            ],
        )
        .ability_policy(
            maintain,
            policy,
            [
                ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
                    .reverse(ModelParticipant::reference())
                    .allow(Model::reference()),
            ],
        )
        .operation_requires_ability(Create::reference(), create)
        .operation_requires_ability(Record::reference(), maintain)
        .operation_requires_ability(Revise::reference(), maintain)
        .operation_requires_ability(RegisterAttempt::reference(), maintain)
        .operation_requires_ability(SaveResult::reference(), maintain)
}
