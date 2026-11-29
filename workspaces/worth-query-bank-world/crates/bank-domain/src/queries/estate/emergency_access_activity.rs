use crate::schema::{EmergencyAccessRecord, EstateCaseRecord, EstateRecords};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_decl::facade::{
    application_query::{
        ApplicationQueryBasisSupport, ApplicationQueryCardinality,
        ApplicationQueryDefinitionBuilder, ApplicationQueryDisclosureContract,
        ApplicationQueryInfluenceContract, ApplicationQueryLaneEligibility,
        ApplicationQueryObservableInfluence, ApplicationQueryOrderingDirection,
    },
    worth_query_application_query,
};

use crate::{
    authorization::ViewEstateCase,
    estate::{
        EmergencyAccessId, EmergencyAccessReason, EmergencyAccessStatus, EstateAction,
        EstateCaseId, EstateMoment, MandatoryReviewId, MandatoryReviewStatus, RestrictedBankField,
    },
    schema::{
        BankSchema, EmergencyAccess, EmergencyAccessIdentityField, EmergencyAccessIssuedAtField,
        EstateCase, EstateCaseIdentityField, ViewEstateEmergencyProtectionCapability,
    },
};

use self::projection::{AccessRow, EstateRow, ReviewRow};

mod live_cause;
mod projection;
#[cfg(test)]
mod tests;

pub use live_cause::EstateEmergencyAccessActivityLiveCause;

worth_query_decl::facade::worth_query_disclosure_classification!(
    EstateEmergencyAccessActivityDisclosure
);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EstateEmergencyAccessActivityQueryParameters;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EstateEmergencyAccessActivityRequest {
    estate: EstateCaseId,
    access: EmergencyAccessId,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EstateEmergencyAccessActivity {
    estate: EstateCaseId,
    accesses: Vec<EstateEmergencyAccessActivityItem>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EstateEmergencyAccessActivityItem {
    access: EmergencyAccessId,
    reason: EmergencyAccessReason,
    status: EmergencyAccessStatus,
    issued_at: EstateMoment,
    expires_at: EstateMoment,
    review: MandatoryReviewId,
    review_status: MandatoryReviewStatus,
}

impl EstateEmergencyAccessActivityRequest {
    pub const fn estate(self) -> EstateCaseId {
        self.estate
    }

    pub const fn capability_request(self) -> EstateAction {
        EstateAction::ViewRestrictedEstateWithEmergencyAccess {
            estate: self.estate,
            access: self.access,
            field: RestrictedBankField::EmergencyAccessActivity,
        }
    }
}

impl EstateEmergencyAccessActivity {
    pub const fn estate(&self) -> EstateCaseId {
        self.estate
    }

    pub fn accesses(&self) -> &[EstateEmergencyAccessActivityItem] {
        &self.accesses
    }

    pub(super) fn from_projection(
        estate: EstateCaseId,
        accesses: Vec<EstateEmergencyAccessActivityItem>,
    ) -> Self {
        Self { estate, accesses }
    }
}

impl EstateEmergencyAccessActivityItem {
    pub const fn access(self) -> EmergencyAccessId {
        self.access
    }

    pub const fn reason(self) -> EmergencyAccessReason {
        self.reason
    }

    pub const fn status(self) -> EmergencyAccessStatus {
        self.status
    }

    pub const fn issued_at(self) -> EstateMoment {
        self.issued_at
    }

    pub const fn expires_at(self) -> EstateMoment {
        self.expires_at
    }

    pub const fn review(self) -> MandatoryReviewId {
        self.review
    }

    pub const fn review_status(self) -> MandatoryReviewStatus {
        self.review_status
    }
}

pub const fn estate_emergency_access_activity(
    estate: EstateCaseId,
    access: EmergencyAccessId,
) -> EstateEmergencyAccessActivityRequest {
    EstateEmergencyAccessActivityRequest { estate, access }
}

worth_query_decl::facade::worth_query_structured_value_binding!(pub EstateEmergencyAccessActivityQueryParametersBinding for EstateEmergencyAccessActivityQueryParameters { identity: "EstateEmergencyAccessActivityQueryParameters" });
worth_query_decl::facade::worth_query_structured_value_binding!(pub EstateEmergencyAccessActivityQueryResultBinding for EstateEmergencyAccessActivity { identity: "EstateEmergencyAccessActivity" });
worth_query_application_query!(
    pub EstateEmergencyAccessActivityQuery for BankSchema,
    identity "EstateEmergencyAccessActivityQuery",
    parameters EstateEmergencyAccessActivityQueryParametersBinding,
    result EstateEmergencyAccessActivityQueryResultBinding,
    scope EstateCase => "EstateCase",
    name "estate_emergency_access_activity"
);
worth_query_decl::facade::worth_query_structured_value_binding!(pub EstateEmergencyAccessActivityRequestBinding for EstateEmergencyAccessActivityRequest { identity: "EstateEmergencyAccessActivityRequest" });
worth_query_decl::facade::worth_query_query_binding!(
    pub EstateEmergencyAccessActivityQueryBinding for EstateEmergencyAccessActivityRequest, schema BankSchema, context crate::schema::BankBindingContext,
    identity "worth.bank.estate-emergency-access-activity-query-binding.v1",
    input EstateEmergencyAccessActivityRequestBinding,
    query EstateEmergencyAccessActivityQuery,
    parameters EstateEmergencyAccessActivityQueryParametersBinding => |_| worth_query_decl::facade::application_query::ApplicationQueryParameterSet::new(),
    result EstateEmergencyAccessActivityQueryResultBinding,
    scope crate::schema::EstateCaseIdentityField,
    field select_field::<_, _, _, <crate::schema::EstateCaseIdentityField as RecordSelection>::Value, _, _>(EstateRecords, EstateCase, EstateCaseRecord, "EstateCaseIdentityField"),
    value EstateEmergencyAccessActivityRequest::estate,
    limits results 1_024
);

impl worth_query_decl::facade::application_query::ApplicationLiveQueryIntent<BankSchema>
    for EstateEmergencyAccessActivityRequest
{
    type Target = EmergencyAccess;
    type LiveCause = EstateEmergencyAccessActivityLiveCause;
}

pub fn estate_emergency_access_activity_definition() -> ApplicationQueryDefinitionBuilder<
    BankSchema,
    EstateEmergencyAccessActivityQuery,
    EstateEmergencyAccessActivityQueryParameters,
    EstateEmergencyAccessActivity,
    EstateCase,
> {
    type Q = EstateEmergencyAccessActivityQuery;
    let field = || {
        crate::schema::encoded_bank_value::<crate::schema::RestrictedBankFieldBinding>(
            RestrictedBankField::EmergencyAccessActivity,
        )
    };
    let no_influence = ApplicationQueryInfluenceContract::forbid_all();
    let live_scope = ApplicationQueryInfluenceContract::permit([
        ApplicationQueryObservableInfluence::LiveMembership,
    ]);
    let collection = ApplicationQueryInfluenceContract::permit([
        ApplicationQueryObservableInfluence::Pagination,
    ]);
    let access_ordering = ApplicationQueryInfluenceContract::permit([
        ApplicationQueryObservableInfluence::Ordering,
        ApplicationQueryObservableInfluence::Pagination,
        ApplicationQueryObservableInfluence::HistoricalMembership,
        ApplicationQueryObservableInfluence::Preview,
        ApplicationQueryObservableInfluence::LiveMembership,
    ]);
    let disclosure = ApplicationQueryDisclosureContract::governed_by(
        EstateEmergencyAccessActivityDisclosure,
        ViewEstateEmergencyProtectionCapability::reference(),
    )
    .use_field_by(
        select_field::<_, _, _, <EstateCaseIdentityField as RecordSelection>::Value, _, _>(
            EstateRecords,
            EstateCase,
            EstateCaseRecord,
            "EstateCaseIdentityField",
        ),
        field(),
        live_scope.clone(),
    )
    .expect("owned record selection is valid")
    .use_field_by(
        select_field::<_, _, _, <EmergencyAccessIdentityField as RecordSelection>::Value, _, _>(
            EstateRecords,
            EmergencyAccess,
            EmergencyAccessRecord,
            "EmergencyAccessIdentityField",
        ),
        field(),
        access_ordering.clone(),
    )
    .expect("owned record selection is valid")
    .use_field_by(
        select_field::<_, _, _, <EmergencyAccessIssuedAtField as RecordSelection>::Value, _, _>(
            EstateRecords,
            EmergencyAccess,
            EmergencyAccessRecord,
            "EmergencyAccessIssuedAtField",
        ),
        field(),
        access_ordering.clone(),
    )
    .expect("owned record selection is valid")
    .disclose_field_by(EstateRow::estate::<Q>(), field(), live_scope)
    .disclose_relation_by(EstateRow::accesses::<Q>(), field(), collection)
    .disclose_field_by(AccessRow::access::<Q>(), field(), access_ordering.clone())
    .disclose_field_by(AccessRow::reason::<Q>(), field(), no_influence.clone())
    .disclose_field_by(AccessRow::status::<Q>(), field(), no_influence.clone())
    .disclose_field_by(AccessRow::issued_at::<Q>(), field(), access_ordering)
    .disclose_field_by(AccessRow::expires_at::<Q>(), field(), no_influence.clone())
    .disclose_relation_by(AccessRow::review::<Q>(), field(), no_influence.clone())
    .disclose_field_by(ReviewRow::review::<Q>(), field(), no_influence.clone())
    .disclose_field_by(ReviewRow::status::<Q>(), field(), no_influence);
    ApplicationQueryDefinitionBuilder::declare(EstateEmergencyAccessActivityQuery::reference())
        .root(EstateCase::reference())
        .scope(EstateCase::reference())
        .result_shape(
            EstateRow::result_shape_builder::<Q, EstateEmergencyAccessActivityQueryResultBinding>()
                .build(),
        )
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(disclosure)
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned().with_preview())
        .lanes(
            ApplicationQueryLaneEligibility::one_shot()
                .with_historical()
                .with_preview()
                .with_live(),
        )
        .requires_ability(ViewEstateCase::reference())
        .order_by(
            AccessRow::issued_at(),
            ApplicationQueryOrderingDirection::Ascending,
        )
        .order_by(
            AccessRow::access(),
            ApplicationQueryOrderingDirection::Ascending,
        )
        .continue_by(EstateRow::accesses())
        .live_by::<EmergencyAccess, EstateEmergencyAccessActivityLiveCause>(
            EstateRow::estate(),
            AccessRow::access(),
        )
}
