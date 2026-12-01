use worth_query_declaration::facade::application_query::ApplicationQueryBasisSupport;
use worth_query_declaration::facade::application_query::ApplicationQueryCardinality;
use worth_query_declaration::facade::application_query::ApplicationQueryDefinitionBuilder;
use worth_query_declaration::facade::application_query::ApplicationQueryDisclosureContract;
use worth_query_declaration::facade::application_query::ApplicationQueryInfluenceContract;
use worth_query_declaration::facade::application_query::ApplicationQueryLaneEligibility;
use worth_query_declaration::facade::application_query::ApplicationQueryLiveCauseBinding;
use worth_query_declaration::facade::application_query::ApplicationQueryOrderingDirection;
use worth_query_declaration::facade::application_query::ApplicationQueryParameterRef;
use worth_query_declaration::facade::application_query::ApplicationQueryParameterSet;
use worth_query_declaration::facade::application_query::ApplicationQueryResultFieldRef;
use worth_query_declaration::facade::application_query::ApplicationQueryResultRelationRef;
use worth_query_declaration::facade::application_query::ApplicationQueryResultShapeBuilder;
use worth_query_declaration::facade::application_query::ForwardResultTraversal;
use worth_query_declaration::facade::application_query::ManyResults;
use worth_query_declaration::facade::application_query::TypedApplicationQueryResultShape;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_declaration::facade::application_schema::ApplicationEncodedScalarValue;
use worth_query_declaration::facade::application_schema::ApplicationScalarValueBinding;
use worth_query_declaration::facade::application_schema::StringApplicationValueBinding;
use worth_query_declaration::worth_query_application_query;

use crate::domain_computation::primary_graph::tests::fixture::application_queries::AccountSummaryParameters;
use crate::domain_computation::primary_graph::tests::fixture::capability::declaration::CapabilityDisclosure;
use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::ElevatedTouchAccountCapability;
use crate::domain_computation::primary_graph::tests::fixture::live_account_query::LiveActivityEffect;
use crate::domain_computation::primary_graph::tests::fixture::live_account_query::LiveActivityEvent;
use crate::domain_computation::primary_graph::tests::fixture::live_account_query::LiveActivityEventBinding;
use crate::domain_computation::primary_graph::tests::fixture::Account;
use crate::domain_computation::primary_graph::tests::fixture::AccountAllActivity;
use crate::domain_computation::primary_graph::tests::fixture::AccountIdentity;
use crate::domain_computation::primary_graph::tests::fixture::Activity;
use crate::domain_computation::primary_graph::tests::fixture::ActivityIdentity;
use crate::domain_computation::primary_graph::tests::fixture::ActivitySequence;
use crate::domain_computation::primary_graph::tests::fixture::CapabilityDisclosureBinding;
use crate::domain_computation::primary_graph::tests::fixture::IdentityExecutionSchema;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationProjection;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationProjectionDenial;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationProjectionRow;

worth_query_declaration::worth_query_disclosure_classification!(ElevatedAccountActivityDisclosure);

worth_query_declaration::worth_query_structured_value_binding!(NestedUnitResultBinding for () { identity: "worth.rust.unit" });

pub struct AccountIdentitySlot;
pub struct AccountIdentityParameter;
pub struct ActivitiesSlot;
pub struct ActivityIdentitySlot;
pub struct ActivitySequenceSlot;

worth_query_declaration::worth_query_portable_type!(AccountIdentitySlot => "worth.query.test.execution.elevated.account_identity_slot.v1");
worth_query_declaration::worth_query_portable_type!(ActivitiesSlot => "worth.query.test.execution.elevated.activities_slot.v1");
worth_query_declaration::worth_query_portable_type!(ActivityIdentitySlot => "worth.query.test.execution.elevated.activity_identity_slot.v1");
worth_query_declaration::worth_query_portable_type!(ActivitySequenceSlot => "worth.query.test.execution.elevated.activity_sequence_slot.v1");

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ElevatedAccountActivityResult {
    pub account: String,
    pub activities: Vec<(String, u64)>,
}
worth_query_declaration::worth_query_portable_type!(ElevatedAccountActivityResult => "worth.query.test.execution.elevated.result.v1");

impl ElevatedAccountActivityResult {
    pub fn account(&self) -> &str {
        &self.account
    }

    pub fn activities(&self) -> &[(String, u64)] {
        &self.activities
    }
}

worth_query_declaration::worth_query_structured_value_binding!(pub ElevatedAccountActivityQueryParametersBinding for AccountSummaryParameters { identity: "AccountSummaryParameters" });
worth_query_declaration::worth_query_structured_value_binding!(pub ElevatedAccountActivityQueryResultBinding for ElevatedAccountActivityResult { identity: "worth.query.test.execution.elevated.result.v1" });
worth_query_application_query!(
    pub ElevatedAccountActivityQuery for IdentityExecutionSchema,
    identity "ElevatedAccountActivityQuery",
    parameters ElevatedAccountActivityQueryParametersBinding,
    result ElevatedAccountActivityQueryResultBinding,
    scope Account => "Account",
    name "elevated_account_activity"
);

pub fn elevated_account_activity_parameters(
    account: impl Into<String>,
) -> ApplicationQueryParameterSet<ElevatedAccountActivityQuery> {
    ApplicationQueryParameterSet::new()
        .bind(account_parameter(), account.into())
        .expect("fixture account identity must encode")
}

pub fn elevated_account_activity_definition() -> ApplicationQueryDefinitionBuilder<
    IdentityExecutionSchema,
    ElevatedAccountActivityQuery,
    AccountSummaryParameters,
    ElevatedAccountActivityResult,
    Account,
> {
    let shape = result_shape();
    let disclosure = disclosure_contract();
    ApplicationQueryDefinitionBuilder::declare(ElevatedAccountActivityQuery::reference())
        .root(Account::reference())
        .scope(Account::reference())
        .result_shape(shape)
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(disclosure)
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned().with_preview())
        .lanes(
            ApplicationQueryLaneEligibility::one_shot()
                .with_historical()
                .with_preview()
                .with_live(),
        )
        .public()
        .parameter(account_parameter())
        .where_equal(
            select_field::<_, _, _, String, _, _>(
                crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords,
                Account,
                crate::domain_computation::primary_graph::tests::fixture::AccountPolicy,
                "AccountIdentity",
            ),
            account_parameter(),
        )
        .order_by(
            activity_sequence(),
            ApplicationQueryOrderingDirection::Ascending,
        )
        .continue_by(activities())
        .live_by::<Activity, ElevatedAccountActivityCause>(account_identity(), activity_identity())
}

pub fn result_shape() -> TypedApplicationQueryResultShape<
    IdentityExecutionSchema,
    ElevatedAccountActivityQuery,
    Account,
    ElevatedAccountActivityResult,
    ElevatedAccountActivityQueryResultBinding,
> {
    let activity = ApplicationQueryResultShapeBuilder::<
        IdentityExecutionSchema,
        ElevatedAccountActivityQuery,
        Activity,
        (),
        NestedUnitResultBinding,
    >::new(Activity::reference())
    .field(activity_identity())
    .field(activity_sequence());
    ApplicationQueryResultShapeBuilder::<
        IdentityExecutionSchema,
        ElevatedAccountActivityQuery,
        Account,
        ElevatedAccountActivityResult,
        ElevatedAccountActivityQueryResultBinding,
    >::new(Account::reference())
    .field(account_identity())
    .relation(activities(), activity)
    .build()
}

pub fn disclosure_contract() -> ApplicationQueryDisclosureContract {
    let influence = ApplicationQueryInfluenceContract::permit_all();
    ApplicationQueryDisclosureContract::governed_by(
        ElevatedAccountActivityDisclosure,
        ElevatedTouchAccountCapability::reference(),
    )
    .use_field_by(
        select_field::<_, _, _, String, _, _>(
            crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords,
            Account,
            crate::domain_computation::primary_graph::tests::fixture::AccountPolicy,
            "AccountIdentity",
        ),
        encoded_disclosure(CapabilityDisclosure::AccountActivity),
        influence.clone(),
    )
    .expect("record field contract")
    .use_field_by(
        select_field::<_, _, _, String, _, _>(
            crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords,
            Activity,
            crate::domain_computation::primary_graph::tests::fixture::ActivityFacts,
            "ActivityIdentity",
        ),
        encoded_disclosure(CapabilityDisclosure::AccountActivity),
        influence.clone(),
    )
    .expect("record field contract")
    .use_field_by(
        select_field::<_, _, _, u64, _, _>(
            crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords,
            Activity,
            crate::domain_computation::primary_graph::tests::fixture::ActivityFacts,
            "ActivitySequence",
        ),
        encoded_disclosure(CapabilityDisclosure::AccountActivity),
        influence.clone(),
    )
    .expect("record field contract")
    .disclose_field_by(
        account_identity(),
        encoded_disclosure(CapabilityDisclosure::AccountActivity),
        influence.clone(),
    )
    .disclose_relation_by(
        activities(),
        encoded_disclosure(CapabilityDisclosure::AccountActivity),
        influence.clone(),
    )
    .disclose_field_by(
        activity_identity(),
        encoded_disclosure(CapabilityDisclosure::AccountActivity),
        influence.clone(),
    )
    .disclose_field_by(
        activity_sequence(),
        encoded_disclosure(CapabilityDisclosure::AccountActivity),
        influence,
    )
}

impl WorthQueryApplicationProjection<IdentityExecutionSchema, ElevatedAccountActivityQuery>
    for ElevatedAccountActivityResult
{
    fn project(
        row: &WorthQueryApplicationProjectionRow<
            '_,
            IdentityExecutionSchema,
            ElevatedAccountActivityQuery,
        >,
    ) -> Result<Self, WorthQueryApplicationProjectionDenial> {
        let activities = row
            .many(activities())?
            .iter()
            .map(|activity| {
                Ok((
                    activity.field(activity_identity())?,
                    activity.field(activity_sequence())?,
                ))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            account: row.field(account_identity())?,
            activities,
        })
    }
}

pub struct ElevatedAccountActivityCause;
worth_query_declaration::worth_query_portable_type!(ElevatedAccountActivityCause => "worth.query.test.execution.elevated.live_cause.v1");

impl
    ApplicationQueryLiveCauseBinding<
        IdentityExecutionSchema,
        ElevatedAccountActivityQuery,
        Account,
        Activity,
    > for ElevatedAccountActivityCause
{
    type Effect = LiveActivityEffect;
    type PayloadBinding = LiveActivityEventBinding;
    type ScopeIdentityBinding =
        worth_query_declaration::facade::application_schema::StringApplicationValueBinding;
    type TargetIdentityBinding =
        worth_query_declaration::facade::application_schema::StringApplicationValueBinding;

    fn effect() -> worth_query_declaration::facade::application_schema::ApplicationEffectRef<
        IdentityExecutionSchema,
        Self::Effect,
        LiveActivityEvent,
    > {
        LiveActivityEffect::reference()
    }

    fn scope_identity(
        payload: &LiveActivityEvent,
    ) -> <Self::ScopeIdentityBinding as ApplicationScalarValueBinding>::Value {
        payload.account().to_owned()
    }

    fn target_identity(
        payload: &LiveActivityEvent,
    ) -> <Self::TargetIdentityBinding as ApplicationScalarValueBinding>::Value {
        payload.activity().to_owned()
    }
}

pub fn account_parameter() -> ApplicationQueryParameterRef<
    ElevatedAccountActivityQuery,
    AccountIdentityParameter,
    StringApplicationValueBinding,
> {
    ApplicationQueryParameterRef::from_query_identifier("account")
}

pub fn account_identity() -> ApplicationQueryResultFieldRef<
    ElevatedAccountActivityQuery,
    AccountIdentitySlot,
    IdentityExecutionSchema,
    AccountIdentity,
> {
    ApplicationQueryResultFieldRef::new(
        "account",
        select_field::<_, _, _, String, _, _>(
            crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords,
            Account,
            crate::domain_computation::primary_graph::tests::fixture::AccountPolicy,
            "AccountIdentity",
        ),
    )
}

pub fn activity_identity() -> ApplicationQueryResultFieldRef<
    ElevatedAccountActivityQuery,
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
    ElevatedAccountActivityQuery,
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
    ElevatedAccountActivityQuery,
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

pub mod session_binding;
