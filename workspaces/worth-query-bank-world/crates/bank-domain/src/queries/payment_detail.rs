use crate::schema::{PaymentIdentity, PaymentRecords};
use worth_query_decl::facade::application_query::{
    ApplicationQueryBasisSupport, ApplicationQueryCardinality, ApplicationQueryDefinitionBuilder,
    ApplicationQueryDisclosureContract, ApplicationQueryLaneEligibility,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::worth_query_application_query;
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationProjection, WorthQueryApplicationProjectionDenial,
    WorthQueryApplicationProjectionRow,
};

use crate::authorization::ViewPayment;
use crate::model::PaymentId;
use crate::reads::PaymentSummary;
use crate::schema::{BankSchema, PaymentIntent};

use super::payment_summary_projection::{payment_summary_shape, project_payment_summary};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PaymentDetailQueryParameters;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PaymentDetailRequest {
    payment: PaymentId,
}

impl PaymentDetailRequest {
    pub const fn new(payment: PaymentId) -> Self {
        Self { payment }
    }

    pub const fn payment(self) -> PaymentId {
        self.payment
    }
}

pub const fn payment(payment: PaymentId) -> PaymentDetailRequest {
    PaymentDetailRequest::new(payment)
}

worth_query_decl::facade::worth_query_structured_value_binding!(pub PaymentDetailQueryParametersBinding for PaymentDetailQueryParameters { identity: "PaymentDetailQueryParameters" });
worth_query_decl::facade::worth_query_structured_value_binding!(pub PaymentDetailQueryResultBinding for PaymentSummary { identity: "PaymentSummary" });
worth_query_application_query!(
    pub PaymentDetailQuery for BankSchema,
    identity "PaymentDetailQuery",
    parameters PaymentDetailQueryParametersBinding,
    result PaymentDetailQueryResultBinding,
    scope PaymentIntent => "PaymentIntent",
    name "payment_detail"
);
worth_query_decl::facade::worth_query_structured_value_binding!(pub PaymentDetailRequestBinding for PaymentDetailRequest { identity: "PaymentDetailRequest" });
worth_query_decl::facade::worth_query_query_binding!(
    pub PaymentDetailQueryBinding for PaymentDetailRequest, schema BankSchema, context crate::schema::BankBindingContext,
    identity "worth.bank.payment-detail-query-binding.v1",
    input PaymentDetailRequestBinding,
    query PaymentDetailQuery,
    parameters PaymentDetailQueryParametersBinding => |_| worth_query_decl::facade::application_query::ApplicationQueryParameterSet::new(),
    result PaymentDetailQueryResultBinding,
    scope crate::schema::PaymentIdentityField,
    field select_field::<_, _, _, <crate::schema::PaymentIdentityField as RecordSelection>::Value, _, _>(PaymentRecords, PaymentIntent, PaymentIdentity, "PaymentIdentityField"),
    value PaymentDetailRequest::payment,
    limits results 1_024

);

pub fn payment_detail_definition() -> ApplicationQueryDefinitionBuilder<
    BankSchema,
    PaymentDetailQuery,
    PaymentDetailQueryParameters,
    PaymentSummary,
    PaymentIntent,
> {
    ApplicationQueryDefinitionBuilder::declare(PaymentDetailQuery::reference())
        .root(PaymentIntent::reference())
        .scope(PaymentIntent::reference())
        .result_shape(
            payment_summary_shape::<
                PaymentDetailQuery,
                PaymentSummary,
                PaymentDetailQueryResultBinding,
            >()
            .build(),
        )
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .requires_ability(ViewPayment::reference())
}

impl WorthQueryApplicationProjection<BankSchema, PaymentDetailQuery> for PaymentSummary {
    fn project(
        row: &WorthQueryApplicationProjectionRow<'_, BankSchema, PaymentDetailQuery>,
    ) -> Result<Self, WorthQueryApplicationProjectionDenial> {
        project_payment_summary(row)
    }
}
