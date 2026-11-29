use crate::schema::{
    AccountAuthorization, AccountRecords, AuthorizationScope, PaymentRecords, PaymentState,
    PrincipalIdentity,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::{
    application_query::{
        ApplicationQueryBasisSupport, ApplicationQueryCardinality,
        ApplicationQueryDefinitionBuilder, ApplicationQueryDisclosureContract,
        ApplicationQueryLaneEligibility, ApplicationQueryOrderingDirection,
        ApplicationQueryRootPath,
    },
    worth_query_application_query,
};
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationProjection, WorthQueryApplicationProjectionDenial,
    WorthQueryApplicationProjectionRow,
};

use crate::{
    authorization::DiscoverOwnAccounts,
    model::CustomerRole,
    reads::PaymentSummary,
    schema::{
        AccountAuthorizedUser, AuthorizationAccount, AuthorizationRole, BankSchema, PaymentIntent,
        PaymentSource, PaymentStatus, PaymentStatusField, Principal,
    },
};

use super::payment_summary_projection::{
    payment_identity, payment_summary_shape, project_payment_summary,
};

pub struct PendingPaymentsQueryParameters;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PendingPaymentsRequest;

pub const fn pending_payments() -> PendingPaymentsRequest {
    PendingPaymentsRequest
}

worth_query_decl::facade::worth_query_structured_value_binding!(pub PendingPaymentsQueryParametersBinding for PendingPaymentsQueryParameters { identity: "PendingPaymentsQueryParameters" });
worth_query_decl::facade::worth_query_structured_value_binding!(pub PendingPaymentsQueryResultBinding for PaymentSummary { identity: "PaymentSummary" });
worth_query_application_query!(
    pub PendingPaymentsQuery for BankSchema,
    identity "PendingPaymentsQuery",
    parameters PendingPaymentsQueryParametersBinding,
    result PendingPaymentsQueryResultBinding,
    scope Principal => "Principal",
    name "pending_payments"
);
worth_query_decl::facade::worth_query_structured_value_binding!(pub PendingPaymentsRequestBinding for PendingPaymentsRequest { identity: "PendingPaymentsRequest" });
worth_query_decl::facade::worth_query_query_binding!(
    pub PendingPaymentsQueryBinding for PendingPaymentsRequest, schema BankSchema, context crate::schema::BankBindingContext,
    identity "worth.bank.pending-payments-query-binding.v1",
    input PendingPaymentsRequestBinding,
    query PendingPaymentsQuery,
    parameters PendingPaymentsQueryParametersBinding => |_| worth_query_decl::facade::application_query::ApplicationQueryParameterSet::new(),
    result PendingPaymentsQueryResultBinding,
    scope crate::schema::PrincipalIdentityField,
    principal_field select_field::<_, _, _, <crate::schema::PrincipalIdentityField as RecordSelection>::Value, _, _>(AccountRecords, Principal, PrincipalIdentity, "PrincipalIdentityField"),
    limits results 1_024

);

pub fn pending_payments_definition() -> ApplicationQueryDefinitionBuilder<
    BankSchema,
    PendingPaymentsQuery,
    PendingPaymentsQueryParameters,
    PaymentSummary,
    Principal,
> {
    let identity = payment_identity();
    ApplicationQueryDefinitionBuilder::declare(PendingPaymentsQuery::reference())
        .root(PaymentIntent::reference())
        .scope(Principal::reference())
        .result_shape(
            payment_summary_shape::<
                PendingPaymentsQuery,
                PaymentSummary,
                PendingPaymentsQueryResultBinding,
            >()
            .build(),
        )
        .cardinality(ApplicationQueryCardinality::Many)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .requires_ability(DiscoverOwnAccounts::reference())
        .root_path(
            ApplicationQueryRootPath::from(Principal::reference())
                .forward(AccountAuthorizedUser::reference())
                .where_equal(
                    select_field::<_, _, _, <AuthorizationRole as RecordSelection>::Value, _, _>(
                        AccountRecords,
                        AccountAuthorization,
                        AuthorizationScope,
                        "AuthorizationRole",
                    ),
                    crate::schema::encoded_bank_value(CustomerRole::Approver),
                )
                .expect("owned record selection is valid")
                .forward(AuthorizationAccount::reference())
                .reverse(PaymentSource::reference())
                .where_equal(
                    select_field::<_, _, _, <PaymentStatusField as RecordSelection>::Value, _, _>(
                        PaymentRecords,
                        PaymentIntent,
                        PaymentState,
                        "PaymentStatusField",
                    ),
                    crate::schema::encoded_bank_value(PaymentStatus::ApprovalRequired),
                )
                .expect("owned record selection is valid"),
        )
        .order_by(identity, ApplicationQueryOrderingDirection::Ascending)
}

impl WorthQueryApplicationProjection<BankSchema, PendingPaymentsQuery> for PaymentSummary {
    fn project(
        row: &WorthQueryApplicationProjectionRow<'_, BankSchema, PendingPaymentsQuery>,
    ) -> Result<Self, WorthQueryApplicationProjectionDenial> {
        project_payment_summary(row)
    }
}
