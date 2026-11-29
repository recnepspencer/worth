use bank_domain::model::{AccountId, BankPrincipalId, BusinessId, InstitutionId};
use bank_domain::schema::*;
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::domain::OperationReads;

use super::{
    AccountEntity, BoundedProjectionState, BusinessEntity, InstitutionEntity, PrincipalEntity,
    ProjectionReader,
};
use crate::bank_projection::BankProjectionDenial;

impl BoundedProjectionState {
    pub(in crate::bank_projection) fn project_account_by_id<Operation, const MUTABLE: bool>(
        &mut self,
        reader: &mut ProjectionReader<'_, '_, Operation, MUTABLE>,
        id: AccountId,
    ) -> Result<AccountEntity, BankProjectionDenial>
    where
        InstitutionAccount: OperationReads<Operation>,

        PersonalOwner: OperationReads<Operation>,
        BusinessAccount: OperationReads<Operation>,
    {
        let account = reader.resolve_entity(
            select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                Identity,
                "AccountIdentity",
            ),
            id,
        )?;
        self.project_account(reader, &account)?;
        Ok(account)
    }

    pub(in crate::bank_projection) fn project_principal<Operation, const MUTABLE: bool>(
        &mut self,
        reader: &mut ProjectionReader<'_, '_, Operation, MUTABLE>,
        id: BankPrincipalId,
    ) -> Result<PrincipalEntity, BankProjectionDenial>
where {
        let principal = reader.resolve_entity(
            select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Principal,
                PrincipalIdentity,
                "PrincipalIdentityField",
            ),
            id,
        )?;
        validate_identity_field(
            reader.decision_field(
                &principal,
                select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(
                    AccountRecords,
                    Principal,
                    PrincipalIdentity,
                    "PrincipalIdentityField",
                ),
            )?,
            id,
            "PrincipalIdentityField",
        )?;
        self.update_builder(|builder| builder.principal(id));
        Ok(principal)
    }

    pub(in crate::bank_projection) fn project_business<Operation, const MUTABLE: bool>(
        &mut self,
        reader: &mut ProjectionReader<'_, '_, Operation, MUTABLE>,
        id: BusinessId,
    ) -> Result<BusinessEntity, BankProjectionDenial>
where {
        let business = reader.resolve_entity(
            select_field::<_, _, _, <BusinessIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Business,
                BusinessIdentity,
                "BusinessIdentityField",
            ),
            id,
        )?;
        validate_identity_field(
            reader.decision_field(
                &business,
                select_field::<_, _, _, <BusinessIdentityField as RecordSelection>::Value, _, _>(
                    AccountRecords,
                    Business,
                    BusinessIdentity,
                    "BusinessIdentityField",
                ),
            )?,
            id,
            "BusinessIdentityField",
        )?;
        self.update_builder(|builder| builder.business(id));
        Ok(business)
    }

    pub(in crate::bank_projection) fn project_admitted_business<Operation, const MUTABLE: bool>(
        &mut self,
        reader: &mut ProjectionReader<'_, '_, Operation, MUTABLE>,
        business: &BusinessEntity,
        expected: BusinessId,
    ) -> Result<(), BankProjectionDenial>
where {
        validate_identity_field(
            reader.decision_field(
                business,
                select_field::<_, _, _, <BusinessIdentityField as RecordSelection>::Value, _, _>(
                    AccountRecords,
                    Business,
                    BusinessIdentity,
                    "BusinessIdentityField",
                ),
            )?,
            expected,
            "BusinessIdentityField",
        )?;
        self.update_builder(|builder| builder.business(expected));
        Ok(())
    }

    pub(in crate::bank_projection) fn project_admitted_institution<
        Operation,
        const MUTABLE: bool,
    >(
        &mut self,
        reader: &mut ProjectionReader<'_, '_, Operation, MUTABLE>,
        institution: &InstitutionEntity,
        expected: InstitutionId,
    ) -> Result<(), BankProjectionDenial>
where {
        validate_identity_field(
            reader.decision_field(
                institution,
                select_field::<_, _, _, <InstitutionIdentityField as RecordSelection>::Value, _, _>(
                    AccountRecords,
                    Institution,
                    InstitutionIdentity,
                    "InstitutionIdentityField",
                ),
            )?,
            expected,
            "InstitutionIdentityField",
        )?;
        self.update_builder(|builder| builder.institution(expected));
        Ok(())
    }

    pub(in crate::bank_projection) fn project_primary_account<Operation, const MUTABLE: bool>(
        &mut self,
        reader: &mut ProjectionReader<'_, '_, Operation, MUTABLE>,
        principal: &PrincipalEntity,
    ) -> Result<Option<AccountEntity>, BankProjectionDenial>
    where
        PersonalOwner: OperationReads<Operation>,

        InstitutionAccount: OperationReads<Operation>,

        BusinessAccount: OperationReads<Operation>,
    {
        let relations = reader.decision_relations_from(PersonalOwner::reference(), principal)?;
        self.project_optional_related_account(reader, relations, "PersonalOwner")
    }

    pub(in crate::bank_projection) fn project_business_account<Operation, const MUTABLE: bool>(
        &mut self,
        reader: &mut ProjectionReader<'_, '_, Operation, MUTABLE>,
        business: &BusinessEntity,
    ) -> Result<Option<AccountEntity>, BankProjectionDenial>
    where
        BusinessAccount: OperationReads<Operation>,

        InstitutionAccount: OperationReads<Operation>,

        PersonalOwner: OperationReads<Operation>,
    {
        let relations = reader.decision_relations_from(BusinessAccount::reference(), business)?;
        self.project_optional_related_account(reader, relations, "BusinessAccount")
    }

    pub(in crate::bank_projection) fn project_institution_cash_account<
        Operation,
        const MUTABLE: bool,
    >(
        &mut self,
        reader: &mut ProjectionReader<'_, '_, Operation, MUTABLE>,
        institution: &InstitutionEntity,
    ) -> Result<AccountEntity, BankProjectionDenial>
    where
        InstitutionCashAccount: OperationReads<Operation>,

        InstitutionAccount: OperationReads<Operation>,

        PersonalOwner: OperationReads<Operation>,
        BusinessAccount: OperationReads<Operation>,
    {
        let relations =
            reader.decision_relations_from(InstitutionCashAccount::reference(), institution)?;
        let [relation] = relations.as_slice() else {
            return Err(if relations.is_empty() {
                BankProjectionDenial::MissingRelation("InstitutionCashAccount")
            } else {
                BankProjectionDenial::AmbiguousRelation("InstitutionCashAccount")
            });
        };
        let account = relation.to().clone();
        self.project_account(reader, &account)?;
        Ok(account)
    }

    fn project_optional_related_account<Operation, Relation, const MUTABLE: bool>(
        &mut self,
        reader: &mut ProjectionReader<'_, '_, Operation, MUTABLE>,
        relations: Vec<
            worth_query_host::facade::primary_graph::WorthQueryInvariantRelation<
                BankSchema,
                Relation,
                impl Sized,
                Account,
            >,
        >,
        relation: &'static str,
    ) -> Result<Option<AccountEntity>, BankProjectionDenial>
    where
        InstitutionAccount: OperationReads<Operation>,

        PersonalOwner: OperationReads<Operation>,
        BusinessAccount: OperationReads<Operation>,
    {
        let account = match relations.as_slice() {
            [] => return Ok(None),
            [relation] => relation.to().clone(),
            _ => return Err(BankProjectionDenial::AmbiguousRelation(relation)),
        };
        self.project_account(reader, &account)?;
        Ok(Some(account))
    }
}

fn validate_identity_field<Value: Eq>(
    actual: Option<Value>,
    expected: Value,
    field: &'static str,
) -> Result<(), BankProjectionDenial> {
    match actual {
        Some(actual) if actual == expected => Ok(()),
        Some(_) => Err(BankProjectionDenial::AmbiguousRelation(field)),
        None => Err(BankProjectionDenial::MissingField(field)),
    }
}
