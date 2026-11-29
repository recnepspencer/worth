use worth_query_declaration::facade::application_query::ApplicationQueryBasisSupport;
use worth_query_declaration::facade::application_query::ApplicationQueryCardinality;
use worth_query_declaration::facade::application_query::ApplicationQueryDefinitionBuilder;
use worth_query_declaration::facade::application_query::ApplicationQueryDisclosureContract;
use worth_query_declaration::facade::application_query::ApplicationQueryInfluenceContract;
use worth_query_declaration::facade::application_query::ApplicationQueryLaneEligibility;
use worth_query_declaration::facade::application_query::ApplicationQueryOptionalResultFieldRef;
use worth_query_declaration::facade::application_query::ApplicationQueryResultFieldRef;
use worth_query_declaration::facade::application_query::ApplicationQueryResultRelationRef;
use worth_query_declaration::facade::application_query::ApplicationQueryResultShapeBuilder;
use worth_query_declaration::facade::application_query::ForwardResultTraversal;
use worth_query_declaration::facade::application_query::ManyResults;
use worth_query_declaration::facade::application_query::TypedApplicationQueryResultShape;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_declaration::facade::application_schema::ApplicationEncodedScalarValue;
use worth_query_declaration::worth_query_application_query;

use crate::domain_computation::primary_graph::tests::fixture::application_queries::AccountSummaryParameters;
use crate::domain_computation::primary_graph::tests::fixture::capability::declaration::CapabilityDisclosure;
use crate::domain_computation::primary_graph::tests::fixture::Account;
use crate::domain_computation::primary_graph::tests::fixture::AccountAllActivity;
use crate::domain_computation::primary_graph::tests::fixture::AccountLabel;
use crate::domain_computation::primary_graph::tests::fixture::AccountNote;
use crate::domain_computation::primary_graph::tests::fixture::AccountStatus;
use crate::domain_computation::primary_graph::tests::fixture::Activity;
use crate::domain_computation::primary_graph::tests::fixture::ActivityIdentity;
use crate::domain_computation::primary_graph::tests::fixture::ActivitySequence;
use crate::domain_computation::primary_graph::tests::fixture::CapabilityDisclosureBinding;
use crate::domain_computation::primary_graph::tests::fixture::IdentityExecutionSchema;
use crate::domain_computation::primary_graph::tests::fixture::TouchAccountCapability;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationDisclosed;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationProjection;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationProjectionDenial;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationProjectionRow;

worth_query_declaration::worth_query_disclosure_classification!(AccountOmissionDisclosure);

worth_query_declaration::worth_query_structured_value_binding!(NestedUnitResultBinding for () { identity: "worth.rust.unit" });

pub struct StatusSlot;
pub struct LabelSlot;
pub struct NoteSlot;
pub struct ActivitiesSlot;
pub struct ActivityIdentitySlot;
pub struct ActivitySequenceSlot;
worth_query_declaration::worth_query_portable_type!(StatusSlot => "worth.query.test.execution.governed_omission.status_slot.v1");
worth_query_declaration::worth_query_portable_type!(LabelSlot => "worth.query.test.execution.governed_omission.label_slot.v1");
worth_query_declaration::worth_query_portable_type!(NoteSlot => "worth.query.test.execution.governed_omission.note_slot.v1");
worth_query_declaration::worth_query_portable_type!(ActivitiesSlot => "worth.query.test.execution.governed_omission.activities_slot.v1");
worth_query_declaration::worth_query_portable_type!(ActivityIdentitySlot => "worth.query.test.execution.governed_omission.activity_identity_slot.v1");
worth_query_declaration::worth_query_portable_type!(ActivitySequenceSlot => "worth.query.test.execution.governed_omission.activity_sequence_slot.v1");

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GovernedAccountOmissionResult {
    pub status: WorthQueryApplicationDisclosed<String>,
    pub label: WorthQueryApplicationDisclosed<String>,
    pub note: WorthQueryApplicationDisclosed<Option<String>>,
    pub activities: WorthQueryApplicationDisclosed<usize>,
}
worth_query_declaration::worth_query_portable_type!(GovernedAccountOmissionResult => "worth.query.test.execution.governed_omission.result.v1");

impl GovernedAccountOmissionResult {
    pub const fn status(&self) -> &WorthQueryApplicationDisclosed<String> {
        &self.status
    }

    pub const fn label(&self) -> &WorthQueryApplicationDisclosed<String> {
        &self.label
    }

    pub const fn note(&self) -> &WorthQueryApplicationDisclosed<Option<String>> {
        &self.note
    }

    pub const fn activities(&self) -> &WorthQueryApplicationDisclosed<usize> {
        &self.activities
    }
}

worth_query_declaration::worth_query_structured_value_binding!(pub GovernedAccountOmissionQueryParametersBinding for AccountSummaryParameters { identity: "AccountSummaryParameters" });
worth_query_declaration::worth_query_structured_value_binding!(pub GovernedAccountOmissionQueryResultBinding for GovernedAccountOmissionResult { identity: "worth.query.test.execution.governed_omission.result.v1" });
worth_query_application_query!(
    pub GovernedAccountOmissionQuery for IdentityExecutionSchema,
    identity "GovernedAccountOmissionQuery",
    parameters GovernedAccountOmissionQueryParametersBinding,
    result GovernedAccountOmissionQueryResultBinding,
    scope Account => "Account",
    name "governed_account_omission"
);

pub fn governed_account_omission_definition() -> ApplicationQueryDefinitionBuilder<
    IdentityExecutionSchema,
    GovernedAccountOmissionQuery,
    AccountSummaryParameters,
    GovernedAccountOmissionResult,
    Account,
> {
    let shape = governed_account_shape();
    let disclosure = governed_account_disclosure();
    ApplicationQueryDefinitionBuilder::declare(GovernedAccountOmissionQuery::reference())
        .root(Account::reference())
        .scope(Account::reference())
        .result_shape(shape)
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(disclosure)
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned().with_preview())
        .lanes(
            ApplicationQueryLaneEligibility::one_shot()
                .with_historical()
                .with_preview(),
        )
        .public()
}

pub fn governed_account_shape() -> TypedApplicationQueryResultShape<
    IdentityExecutionSchema,
    GovernedAccountOmissionQuery,
    Account,
    GovernedAccountOmissionResult,
    GovernedAccountOmissionQueryResultBinding,
> {
    let activity = ApplicationQueryResultShapeBuilder::<
        IdentityExecutionSchema,
        GovernedAccountOmissionQuery,
        Activity,
        (),
        NestedUnitResultBinding,
    >::new(Activity::reference())
    .field(activity_identity())
    .field(activity_sequence());
    ApplicationQueryResultShapeBuilder::<
        IdentityExecutionSchema,
        GovernedAccountOmissionQuery,
        Account,
        GovernedAccountOmissionResult,
        GovernedAccountOmissionQueryResultBinding,
    >::new(Account::reference())
    .field(status())
    .field(label())
    .optional_field(note())
    .relation(activities(), activity)
    .build()
}

pub fn governed_account_disclosure() -> ApplicationQueryDisclosureContract {
    ApplicationQueryDisclosureContract::governed_by(
        AccountOmissionDisclosure,
        TouchAccountCapability::reference(),
    )
    .disclose_field_by(
        status(),
        encoded_disclosure(CapabilityDisclosure::AccountActivity),
        ApplicationQueryInfluenceContract::forbid_all(),
    )
    .disclose_field_by(
        label(),
        encoded_disclosure(CapabilityDisclosure::PrivateLabel),
        ApplicationQueryInfluenceContract::forbid_all(),
    )
    .disclose_optional_field_by(
        note(),
        encoded_disclosure(CapabilityDisclosure::PrivateLabel),
        ApplicationQueryInfluenceContract::forbid_all(),
    )
    .disclose_relation_by(
        activities(),
        encoded_disclosure(CapabilityDisclosure::PrivateLabel),
        ApplicationQueryInfluenceContract::forbid_all(),
    )
    .disclose_field_by(
        activity_identity(),
        encoded_disclosure(CapabilityDisclosure::PrivateLabel),
        ApplicationQueryInfluenceContract::forbid_all(),
    )
    .disclose_field_by(
        activity_sequence(),
        encoded_disclosure(CapabilityDisclosure::PrivateLabel),
        ApplicationQueryInfluenceContract::forbid_all(),
    )
}

impl WorthQueryApplicationProjection<IdentityExecutionSchema, GovernedAccountOmissionQuery>
    for GovernedAccountOmissionResult
{
    fn project(
        row: &WorthQueryApplicationProjectionRow<
            '_,
            IdentityExecutionSchema,
            GovernedAccountOmissionQuery,
        >,
    ) -> Result<Self, WorthQueryApplicationProjectionDenial> {
        let activities = match row.disclosed_many(activities())? {
            WorthQueryApplicationDisclosed::Disclosed(rows) => {
                WorthQueryApplicationDisclosed::Disclosed(rows.len())
            }
            WorthQueryApplicationDisclosed::Omitted(omission) => {
                WorthQueryApplicationDisclosed::Omitted(omission)
            }
        };
        Ok(Self {
            status: row.disclosed_field(status())?,
            label: row.disclosed_field(label())?,
            note: row.disclosed_optional_field(note())?,
            activities,
        })
    }
}

pub fn status() -> ApplicationQueryResultFieldRef<
    GovernedAccountOmissionQuery,
    StatusSlot,
    IdentityExecutionSchema,
    AccountStatus,
> {
    ApplicationQueryResultFieldRef::new(
        "status",
        select_field::<_, _, _, String, _, _>(
            crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords,
            Account,
            crate::domain_computation::primary_graph::tests::fixture::AccountPolicy,
            "AccountStatus",
        ),
    )
}

pub fn label() -> ApplicationQueryResultFieldRef<
    GovernedAccountOmissionQuery,
    LabelSlot,
    IdentityExecutionSchema,
    AccountLabel,
> {
    ApplicationQueryResultFieldRef::new(
        "label",
        select_field::<_, _, _, String, _, _>(
            crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords,
            Account,
            crate::domain_computation::primary_graph::tests::fixture::AccountPolicy,
            "AccountLabel",
        ),
    )
}

pub fn note() -> ApplicationQueryOptionalResultFieldRef<
    GovernedAccountOmissionQuery,
    NoteSlot,
    IdentityExecutionSchema,
    AccountNote,
> {
    ApplicationQueryOptionalResultFieldRef::new(
        "note",
        select_field::<_, _, _, String, _, _>(
            crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords,
            Account,
            crate::domain_computation::primary_graph::tests::fixture::AccountPolicy,
            "AccountNote",
        ),
    )
}

pub fn activity_identity() -> ApplicationQueryResultFieldRef<
    GovernedAccountOmissionQuery,
    ActivityIdentitySlot,
    IdentityExecutionSchema,
    ActivityIdentity,
> {
    ApplicationQueryResultFieldRef::new(
        "activity",
        select_field::<_, _, _, String, _, _>(
            crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords,
            Activity,
            crate::domain_computation::primary_graph::tests::fixture::ActivityFacts,
            "ActivityIdentity",
        ),
    )
}

pub fn activity_sequence() -> ApplicationQueryResultFieldRef<
    GovernedAccountOmissionQuery,
    ActivitySequenceSlot,
    IdentityExecutionSchema,
    ActivitySequence,
> {
    ApplicationQueryResultFieldRef::new(
        "sequence",
        select_field::<_, _, _, u64, _, _>(
            crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords,
            Activity,
            crate::domain_computation::primary_graph::tests::fixture::ActivityFacts,
            "ActivitySequence",
        ),
    )
}

pub fn activities() -> ApplicationQueryResultRelationRef<
    GovernedAccountOmissionQuery,
    ActivitiesSlot,
    IdentityExecutionSchema,
    AccountAllActivity,
    Account,
    Activity,
    ForwardResultTraversal,
    ManyResults,
> {
    ApplicationQueryResultRelationRef::forward_many("activities", AccountAllActivity::reference())
}

pub fn encoded_disclosure(
    value: CapabilityDisclosure,
) -> ApplicationEncodedScalarValue<CapabilityDisclosureBinding> {
    ApplicationEncodedScalarValue::try_new(value).expect("fixture disclosure must encode")
}
