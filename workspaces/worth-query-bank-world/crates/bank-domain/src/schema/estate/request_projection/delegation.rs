use crate::schema::{
    Account, AccountRecords, Branch, BranchIdentity, CapabilityGrant, CapabilityGrantRecord,
    EstateCaseRecord, EstateRecords, Identity, Institution, InstitutionIdentity, Principal,
    PrincipalIdentity,
};
use worth_query_decl::facade::application_capability::{
    ApplicationCapabilityDelegationRequest, ApplicationCapabilityDelegationRequestProjection,
    ApplicationCapabilityDelegationRequestProjectionDenial, ApplicationCapabilityEntitySelector,
    ApplicationCapabilityRelatedEntitySelector, ApplicationCapabilityRequestContext,
    ApplicationCapabilityRequestProjection, ApplicationCapabilityValueBinding,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};

use crate::{
    estate::EstateAction,
    schema::{
        AccountIdentity, BankSchema, BranchIdentityField, CapabilityAccount, CapabilityBranch,
        CapabilityDelegationLimitField, CapabilityGrantIdentityField, CapabilityInstitution,
        CapabilityValidFromField, CapabilityValidThroughField, CapabilityWorkflowStageField,
        EstateActionContext, EstateCase, EstateCaseIdentityField, InstitutionIdentityField,
        PrincipalIdentityField,
    },
};

use super::super::*;

macro_rules! delegation_request {
    ($($capability:ty),+ $(,)?) => {
        $(
            impl ApplicationCapabilityDelegationRequest<BankSchema, $capability> for EstateAction {
                type Scope = EstateCase;
                type Context = EstateActionContext;

                fn delegation_request(
                    &self,
                ) -> Result<
                    ApplicationCapabilityDelegationRequestProjection<
                        BankSchema,
                        Self::Scope,
                        Self::Context,
                    >,
                    ApplicationCapabilityDelegationRequestProjectionDenial,
                > {
                    project(*self)
                }
            }
        )+
    };
}

delegation_request!(
    NotifyDeathEstateCapability,
    RetransmitDeathNoticeEstateCapability,
    FreezeEstateAccountCapability,
    OpenEstateCaseCapability,
    RecognizeEstateExecutorCapability,
    DelegateEstateCapability,
    RevokeEstateCapability,
    RequestEstateEmergencyAccessCapability,
    ApproveEstateEmergencyAccessCapability,
    RevokeEstateEmergencyAccessCapability,
    CompleteEstateMandatoryReviewCapability,
    ReleaseEstateCapability,
    DisburseEstateCapability,
    ViewEstateAdministrationCapability,
    ViewEstateIdentityVerificationCapability,
    ViewEstateLegalComplianceCapability,
    ViewEstateEmergencyProtectionCapability,
    ViewEstateMandatoryReviewCapability,
);

fn project(
    action: EstateAction,
) -> Result<
    ApplicationCapabilityDelegationRequestProjection<BankSchema, EstateCase, EstateActionContext>,
    ApplicationCapabilityDelegationRequestProjectionDenial,
> {
    let EstateAction::DelegateCapability {
        estate,
        parent,
        child,
    } = action
    else {
        return Err(
            ApplicationCapabilityDelegationRequestProjectionDenial::input_variant(
                "DelegateEstateCapabilityOperation",
            ),
        );
    };
    let scope = child.scope;
    if scope.estate != estate {
        return Err(
            ApplicationCapabilityDelegationRequestProjectionDenial::input_variant(
                "delegated capability estate",
            ),
        );
    }
    ApplicationCapabilityDelegationRequestProjection::new(
        target(scope),
        ApplicationCapabilityEntitySelector::new(
            select_field::<_, _, _, <CapabilityGrantIdentityField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityGrantIdentityField"),
            crate::schema::encoded_bank_value::<crate::schema::CapabilityGrantIdBinding>(parent),
        )
        .unwrap(),
        ApplicationCapabilityEntitySelector::new(
            select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(AccountRecords, Principal, PrincipalIdentity, "PrincipalIdentityField"),
            crate::schema::encoded_bank_value::<crate::schema::BankPrincipalIdBinding>(
                child.grantee,
            ),
        )
        .unwrap(),
        format!("bank-capability-grant:{}", child.id.get()),
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, <CapabilityGrantIdentityField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityGrantIdentityField"),
            crate::schema::encoded_bank_value::<crate::schema::CapabilityGrantIdBinding>(child.id),
        )
        .unwrap(),
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, <CapabilityWorkflowStageField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityWorkflowStageField"),
            crate::schema::encoded_bank_value::<crate::schema::EstateWorkflowStageBinding>(
                scope.workflow_stage,
            ),
        )
        .unwrap(),
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, <CapabilityValidFromField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityValidFromField"),
            crate::schema::encoded_bank_value::<crate::schema::EstateMomentBinding>(
                scope.validity.not_before(),
            ),
        )
        .unwrap(),
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, <CapabilityValidThroughField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityValidThroughField"),
            crate::schema::encoded_bank_value::<crate::schema::EstateMomentBinding>(
                scope.validity.not_after(),
            ),
        )
        .unwrap(),
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, <CapabilityDelegationLimitField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityDelegationLimitField"),
            crate::schema::encoded_bank_value::<crate::schema::DelegationLimitBinding>(
                scope.delegation,
            ),
        )
        .unwrap(),
        [
            ApplicationCapabilityRelatedEntitySelector::new(
                CapabilityInstitution::reference(),
                ApplicationCapabilityEntitySelector::new(
                    select_field::<_, _, _, <InstitutionIdentityField as RecordSelection>::Value, _, _>(AccountRecords, Institution, InstitutionIdentity, "InstitutionIdentityField"),
                    crate::schema::encoded_bank_value::<crate::schema::InstitutionIdBinding>(
                        scope.institution,
                    ),
                )
                .unwrap(),
            ),
            ApplicationCapabilityRelatedEntitySelector::new(
                CapabilityBranch::reference(),
                ApplicationCapabilityEntitySelector::new(
                    select_field::<_, _, _, <BranchIdentityField as RecordSelection>::Value, _, _>(EstateRecords, Branch, BranchIdentity, "BranchIdentityField"),
                    crate::schema::encoded_bank_value::<crate::schema::BranchIdBinding>(
                        scope.branch,
                    ),
                )
                .unwrap(),
            ),
        ],
    )
}

fn target(
    scope: crate::estate::EstateCapabilityScope,
) -> ApplicationCapabilityRequestProjection<BankSchema, EstateCase, EstateActionContext> {
    let mut target = ApplicationCapabilityRequestProjection::new(
        ApplicationCapabilityEntitySelector::new(
            select_field::<_, _, _, <EstateCaseIdentityField as RecordSelection>::Value, _, _>(
                EstateRecords,
                EstateCase,
                EstateCaseRecord,
                "EstateCaseIdentityField",
            ),
            crate::schema::encoded_bank_value::<crate::schema::EstateCaseIdBinding>(scope.estate),
        )
        .unwrap(),
        crate::schema::encoded_bank_value::<crate::schema::EstateCapabilityOperationBinding>(
            scope.operation,
        ),
        crate::schema::encoded_bank_value::<crate::schema::EstateCapabilityPurposeBinding>(
            scope.purpose,
        ),
        ApplicationCapabilityRequestContext::new(EstateActionContext::reference()),
    );
    if let Some(account) = scope.account {
        target = target.related_entity(ApplicationCapabilityRelatedEntitySelector::new(
            CapabilityAccount::reference(),
            ApplicationCapabilityEntitySelector::new(
                select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(
                    AccountRecords,
                    Account,
                    Identity,
                    "AccountIdentity",
                ),
                crate::schema::encoded_bank_value::<crate::schema::AccountIdBinding>(account),
            )
            .unwrap(),
        ));
    }
    if let Some(field) = scope.field {
        target = target.field(crate::schema::encoded_bank_value::<
            crate::schema::RestrictedBankFieldBinding,
        >(field));
    }
    if let Some(amount) = scope.amount_ceiling {
        target = target.magnitude(crate::schema::encoded_bank_value::<
            crate::schema::UsdMoneyBinding,
        >(amount));
    }
    target
}
