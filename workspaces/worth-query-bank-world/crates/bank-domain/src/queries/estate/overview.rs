use crate::schema::{EstateCaseRecord, EstateRecords};
use worth_query_decl::facade::application_query::{
    ApplicationQueryBasisSupport, ApplicationQueryCardinality, ApplicationQueryDefinitionBuilder,
    ApplicationQueryDisclosureContract, ApplicationQueryLaneEligibility,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::worth_query_application_query;

use crate::authorization::ViewEstateCase;
use crate::estate::EstateCaseId;
use crate::reads::EstateCaseOverview;
use crate::schema::{BankSchema, EstateCase};

use super::overview_shape::overview_shape;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EstateCaseOverviewQueryParameters;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EstateCaseOverviewRequest {
    estate: EstateCaseId,
}

impl EstateCaseOverviewRequest {
    pub const fn new(estate: EstateCaseId) -> Self {
        Self { estate }
    }

    pub const fn estate(self) -> EstateCaseId {
        self.estate
    }
}

pub const fn estate_case(estate: EstateCaseId) -> EstateCaseOverviewRequest {
    EstateCaseOverviewRequest::new(estate)
}

worth_query_decl::facade::worth_query_structured_value_binding!(pub EstateCaseOverviewQueryParametersBinding for EstateCaseOverviewQueryParameters { identity: "EstateCaseOverviewQueryParameters" });
worth_query_decl::facade::worth_query_structured_value_binding!(pub EstateCaseOverviewQueryResultBinding for EstateCaseOverview { identity: "EstateCaseOverview" });
worth_query_application_query!(
    pub EstateCaseOverviewQuery for BankSchema,
    identity "EstateCaseOverviewQuery",
    parameters EstateCaseOverviewQueryParametersBinding,
    result EstateCaseOverviewQueryResultBinding,
    scope EstateCase => "EstateCase",
    name "estate_case_overview"
);
worth_query_decl::facade::worth_query_structured_value_binding!(pub EstateCaseOverviewRequestBinding for EstateCaseOverviewRequest { identity: "EstateCaseOverviewRequest" });
worth_query_decl::facade::worth_query_query_binding!(
    pub EstateCaseOverviewQueryBinding for EstateCaseOverviewRequest, schema BankSchema, context crate::schema::BankBindingContext,
    identity "worth.bank.estate-case-overview-query-binding.v1",
    input EstateCaseOverviewRequestBinding,
    query EstateCaseOverviewQuery,
    parameters EstateCaseOverviewQueryParametersBinding => |_| worth_query_decl::facade::application_query::ApplicationQueryParameterSet::new(),
    result EstateCaseOverviewQueryResultBinding,
    scope crate::schema::EstateCaseIdentityField,
    field select_field::<_, _, _, <crate::schema::EstateCaseIdentityField as RecordSelection>::Value, _, _>(EstateRecords, EstateCase, EstateCaseRecord, "EstateCaseIdentityField"),
    value EstateCaseOverviewRequest::estate,
    limits results 1_024

);

pub fn estate_case_overview_definition() -> ApplicationQueryDefinitionBuilder<
    BankSchema,
    EstateCaseOverviewQuery,
    EstateCaseOverviewQueryParameters,
    EstateCaseOverview,
    EstateCase,
> {
    ApplicationQueryDefinitionBuilder::declare(EstateCaseOverviewQuery::reference())
        .root(EstateCase::reference())
        .scope(EstateCase::reference())
        .result_shape(overview_shape())
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned().with_preview())
        .lanes(ApplicationQueryLaneEligibility::one_shot().with_preview())
        .requires_ability(ViewEstateCase::reference())
}
