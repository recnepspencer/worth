use crate::schema::{EstateCaseRecord, EstateRecords};
use worth_query_decl::facade::application_query::{
    ApplicationQueryBasisSupport, ApplicationQueryCardinality, ApplicationQueryDefinitionBuilder,
    ApplicationQueryLaneEligibility,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::worth_query_application_query;

use crate::{
    authorization::ViewEstateCase,
    estate::{EstateAction, EstateCapabilityPurpose, EstateCaseId, RestrictedBankField},
    reads::EstateGovernanceContext,
    schema::{BankSchema, EstateCase},
};

use super::{governance_disclosure::governance_disclosure, governance_shape::governance_shape};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EstateGovernanceQueryParameters;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EstateGovernanceRequest {
    estate: EstateCaseId,
}

impl EstateGovernanceRequest {
    pub const fn estate(self) -> EstateCaseId {
        self.estate
    }

    pub const fn capability_request(self) -> EstateAction {
        EstateAction::ViewRestrictedEstate {
            estate: self.estate,
            field: RestrictedBankField::GovernanceMetadata,
            purpose: EstateCapabilityPurpose::EstateAdministration,
        }
    }
}

pub const fn estate_governance_context(estate: EstateCaseId) -> EstateGovernanceRequest {
    EstateGovernanceRequest { estate }
}

worth_query_decl::facade::worth_query_structured_value_binding!(pub EstateGovernanceQueryParametersBinding for EstateGovernanceQueryParameters { identity: "EstateGovernanceQueryParameters" });
worth_query_decl::facade::worth_query_structured_value_binding!(pub EstateGovernanceQueryResultBinding for EstateGovernanceContext { identity: "EstateGovernanceContext" });
worth_query_application_query!(
    pub EstateGovernanceQuery for BankSchema,
    identity "EstateGovernanceQuery",
    parameters EstateGovernanceQueryParametersBinding,
    result EstateGovernanceQueryResultBinding,
    scope EstateCase => "EstateCase",
    name "estate_governance_context"
);
worth_query_decl::facade::worth_query_structured_value_binding!(pub EstateGovernanceRequestBinding for EstateGovernanceRequest { identity: "EstateGovernanceRequest" });
worth_query_decl::facade::worth_query_query_binding!(
    pub EstateGovernanceQueryBinding for EstateGovernanceRequest, schema BankSchema, context crate::schema::BankBindingContext,
    identity "worth.bank.estate-governance-query-binding.v1",
    input EstateGovernanceRequestBinding,
    query EstateGovernanceQuery,
    parameters EstateGovernanceQueryParametersBinding => |_| worth_query_decl::facade::application_query::ApplicationQueryParameterSet::new(),
    result EstateGovernanceQueryResultBinding,
    scope crate::schema::EstateCaseIdentityField,
    field select_field::<_, _, _, <crate::schema::EstateCaseIdentityField as RecordSelection>::Value, _, _>(EstateRecords, EstateCase, EstateCaseRecord, "EstateCaseIdentityField"),
    value EstateGovernanceRequest::estate,
    limits results 1_024
);

pub fn estate_governance_definition() -> ApplicationQueryDefinitionBuilder<
    BankSchema,
    EstateGovernanceQuery,
    EstateGovernanceQueryParameters,
    EstateGovernanceContext,
    EstateCase,
> {
    ApplicationQueryDefinitionBuilder::declare(EstateGovernanceQuery::reference())
        .root(EstateCase::reference())
        .scope(EstateCase::reference())
        .result_shape(governance_shape())
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(governance_disclosure())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .requires_ability(ViewEstateCase::reference())
}
