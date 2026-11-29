use crate::schema::{
    CapabilityGrant, CapabilityGrantRecord, EstateCaseRecord, EstateRecords, LegalAuthority,
    LegalAuthorityRecord,
};
use worth_query_decl::facade::application_capability::{
    ApplicationCapabilityEntitySelector, ApplicationCapabilityRequest,
    ApplicationCapabilityRequestContext, ApplicationCapabilityRequestProjection,
    ApplicationCapabilityRequestProjectionDenial, ApplicationCapabilityRevocationRequest,
    ApplicationCapabilityRevocationRequestProjection,
    ApplicationCapabilityRevocationRequestProjectionDenial,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};

use crate::{
    estate::EstateAction,
    schema::{
        BankSchema, CapabilityGrantIdentityField, DelegateEstateCapability, EstateActionContext,
        EstateCase, EstateCaseIdentityField, EstateLegalAuthoritySlot, LegalAuthorityIdentityField,
        OpenEstateCaseCapability, RecognizeEstateExecutorCapability, ReleaseEstateCapability,
        RetransmitDeathNoticeEstateCapability, RevokeEstateCapability,
        ViewEstateAdministrationCapability, ViewEstateIdentityVerificationCapability,
        ViewEstateLegalComplianceCapability, ViewEstateMandatoryReviewCapability,
    },
};

#[path = "request_projection/death_notification.rs"]
mod death_notification;
#[path = "request_projection/delegation.rs"]
mod delegation;
#[path = "request_projection/disbursement.rs"]
mod disbursement;
#[path = "request_projection/emergency_elevation.rs"]
mod emergency_elevation;
#[path = "request_projection/emergency_use.rs"]
mod emergency_use;
#[path = "request_projection/freeze.rs"]
mod freeze;

macro_rules! simple_estate_request {
    ($capability:ty, $operation:pat) => {
        impl ApplicationCapabilityRequest<BankSchema, $capability> for EstateAction {
            type Scope = EstateCase;
            type Context = EstateActionContext;

            fn capability_request(
                &self,
            ) -> Result<
                ApplicationCapabilityRequestProjection<BankSchema, Self::Scope, Self::Context>,
                ApplicationCapabilityRequestProjectionDenial,
            > {
                let $operation = *self else {
                    return Err(ApplicationCapabilityRequestProjectionDenial::input_variant(
                        "estate operation input",
                    ));
                };
                Ok(estate_request(
                    self,
                    self.estate().expect("matched estate operation"),
                ))
            }
        }
    };
}

simple_estate_request!(
    RetransmitDeathNoticeEstateCapability,
    EstateAction::RetransmitDeathNotice { .. }
);
simple_estate_request!(
    OpenEstateCaseCapability,
    EstateAction::OpenEstateCase { .. }
);
simple_estate_request!(
    DelegateEstateCapability,
    EstateAction::DelegateCapability { .. }
);
simple_estate_request!(
    RevokeEstateCapability,
    EstateAction::RevokeCapability { .. }
);
impl ApplicationCapabilityRequest<BankSchema, ReleaseEstateCapability> for EstateAction {
    type Scope = EstateCase;
    type Context = EstateActionContext;

    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<BankSchema, Self::Scope, Self::Context>,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        let EstateAction::ReleaseEstate { estate, .. } = *self else {
            return Err(ApplicationCapabilityRequestProjectionDenial::input_variant(
                "estate release operation input",
            ));
        };
        Ok(estate_request(self, estate))
    }
}

impl ApplicationCapabilityRevocationRequest<BankSchema, RevokeEstateCapability> for EstateAction {
    fn capability_revocation_target(
        &self,
    ) -> Result<
        ApplicationCapabilityRevocationRequestProjection<BankSchema>,
        ApplicationCapabilityRevocationRequestProjectionDenial,
    > {
        let EstateAction::RevokeCapability { grant, .. } = *self else {
            return Err(
                ApplicationCapabilityRevocationRequestProjectionDenial::input_variant(
                    "RevokeEstateCapabilityOperation",
                ),
            );
        };
        Ok(ApplicationCapabilityRevocationRequestProjection::new(
            ApplicationCapabilityEntitySelector::new(
                select_field::<
                    _,
                    _,
                    _,
                    <CapabilityGrantIdentityField as RecordSelection>::Value,
                    _,
                    _,
                >(
                    EstateRecords,
                    CapabilityGrant,
                    CapabilityGrantRecord,
                    "CapabilityGrantIdentityField",
                ),
                crate::schema::encoded_bank_value::<crate::schema::CapabilityGrantIdBinding>(grant),
            )
            .unwrap(),
        ))
    }
}

macro_rules! view_request {
    ($capability:ty) => {
        impl ApplicationCapabilityRequest<BankSchema, $capability> for EstateAction {
            type Scope = EstateCase;
            type Context = EstateActionContext;

            fn capability_request(
                &self,
            ) -> Result<
                ApplicationCapabilityRequestProjection<BankSchema, Self::Scope, Self::Context>,
                ApplicationCapabilityRequestProjectionDenial,
            > {
                let EstateAction::ViewRestrictedEstate {
                    estate,
                    field,
                    purpose,
                } = *self
                else {
                    return Err(ApplicationCapabilityRequestProjectionDenial::input_variant(
                        "ViewRestrictedEstateOperation",
                    ));
                };
                Ok(ApplicationCapabilityRequestProjection::new(
                    ApplicationCapabilityEntitySelector::new(
                        select_field::<
                            _,
                            _,
                            _,
                            <EstateCaseIdentityField as RecordSelection>::Value,
                            _,
                            _,
                        >(
                            EstateRecords,
                            EstateCase,
                            EstateCaseRecord,
                            "EstateCaseIdentityField",
                        ),
                        crate::schema::encoded_bank_value::<crate::schema::EstateCaseIdBinding>(
                            estate,
                        ),
                    )
                    .unwrap(),
                    crate::schema::encoded_bank_value::<
                        crate::schema::EstateCapabilityOperationBinding,
                    >(self.operation()),
                    crate::schema::encoded_bank_value::<
                        crate::schema::EstateCapabilityPurposeBinding,
                    >(purpose),
                    ApplicationCapabilityRequestContext::new(EstateActionContext::reference()),
                )
                .field(crate::schema::encoded_bank_value::<
                    crate::schema::RestrictedBankFieldBinding,
                >(field)))
            }
        }
    };
}

view_request!(ViewEstateAdministrationCapability);
view_request!(ViewEstateIdentityVerificationCapability);
view_request!(ViewEstateLegalComplianceCapability);
view_request!(ViewEstateMandatoryReviewCapability);

impl ApplicationCapabilityRequest<BankSchema, RecognizeEstateExecutorCapability> for EstateAction {
    type Scope = EstateCase;
    type Context = EstateActionContext;

    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<BankSchema, Self::Scope, Self::Context>,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        let EstateAction::RecognizeExecutor {
            estate, authority, ..
        } = *self
        else {
            return Err(ApplicationCapabilityRequestProjectionDenial::input_variant(
                "RecognizeEstateExecutorOperation",
            ));
        };
        Ok(ApplicationCapabilityRequestProjection::new(
            ApplicationCapabilityEntitySelector::new(
                select_field::<_, _, _, <EstateCaseIdentityField as RecordSelection>::Value, _, _>(
                    EstateRecords,
                    EstateCase,
                    EstateCaseRecord,
                    "EstateCaseIdentityField",
                ),
                crate::schema::encoded_bank_value::<crate::schema::EstateCaseIdBinding>(estate),
            )
            .unwrap(),
            crate::schema::encoded_bank_value::<crate::schema::EstateCapabilityOperationBinding>(
                self.operation(),
            ),
            crate::schema::encoded_bank_value::<crate::schema::EstateCapabilityPurposeBinding>(
                self.purpose(),
            ),
            ApplicationCapabilityRequestContext::new(EstateActionContext::reference()).entity(
                EstateLegalAuthoritySlot::reference(),
                ApplicationCapabilityEntitySelector::new(
                    select_field::<
                        _,
                        _,
                        _,
                        <LegalAuthorityIdentityField as RecordSelection>::Value,
                        _,
                        _,
                    >(
                        EstateRecords,
                        LegalAuthority,
                        LegalAuthorityRecord,
                        "LegalAuthorityIdentityField",
                    ),
                    crate::schema::encoded_bank_value::<crate::schema::LegalAuthorityIdBinding>(
                        authority,
                    ),
                )
                .unwrap(),
            ),
        ))
    }
}

fn estate_request(
    action: &EstateAction,
    estate: crate::estate::EstateCaseId,
) -> ApplicationCapabilityRequestProjection<BankSchema, EstateCase, EstateActionContext> {
    ApplicationCapabilityRequestProjection::new(
        ApplicationCapabilityEntitySelector::new(
            select_field::<_, _, _, <EstateCaseIdentityField as RecordSelection>::Value, _, _>(
                EstateRecords,
                EstateCase,
                EstateCaseRecord,
                "EstateCaseIdentityField",
            ),
            crate::schema::encoded_bank_value::<crate::schema::EstateCaseIdBinding>(estate),
        )
        .unwrap(),
        crate::schema::encoded_bank_value::<crate::schema::EstateCapabilityOperationBinding>(
            action.operation(),
        ),
        crate::schema::encoded_bank_value::<crate::schema::EstateCapabilityPurposeBinding>(
            action.purpose(),
        ),
        ApplicationCapabilityRequestContext::new(EstateActionContext::reference()),
    )
}
