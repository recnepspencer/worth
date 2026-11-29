use worth_query_declaration::facade::application_query::ApplicationQueryBasisSupport;
use worth_query_declaration::facade::application_query::ApplicationQueryCardinality;
use worth_query_declaration::facade::application_query::ApplicationQueryDefinitionBuilder;
use worth_query_declaration::facade::application_query::ApplicationQueryDisclosureContract;
use worth_query_declaration::facade::application_query::ApplicationQueryInfluenceContract;
use worth_query_declaration::facade::application_query::ApplicationQueryLaneEligibility;
use worth_query_declaration::facade::application_query::ApplicationQueryLiveCauseBinding;
use worth_query_declaration::facade::application_query::ApplicationQueryObservableInfluence;
use worth_query_declaration::facade::application_query::ApplicationQueryOrderingDirection;
use worth_query_declaration::facade::application_query::ApplicationQueryParameterRef;
use worth_query_declaration::facade::application_query::ApplicationQueryParameterSet;
use worth_query_declaration::facade::application_query::ApplicationQueryResultFieldRef;
use worth_query_declaration::facade::application_query::ApplicationQueryResultRelationRef;
use worth_query_declaration::facade::application_query::ApplicationQueryResultShapeBuilder;
use worth_query_declaration::facade::application_query::ForwardResultTraversal;
use worth_query_declaration::facade::application_query::ManyResults;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_declaration::facade::application_schema::ApplicationEncodedScalarValue;
use worth_query_declaration::facade::application_schema::ApplicationScalarValueBinding;
use worth_query_declaration::facade::application_schema::ApplicationStructuredValueBinding;
use worth_query_declaration::facade::application_schema::StringApplicationValueBinding;
use worth_query_declaration::worth_query_application_query;

use crate::domain_computation::primary_graph::tests::fixture::application_queries::AccountSummaryParameters;
use crate::domain_computation::primary_graph::tests::fixture::capability::declaration::CapabilityDisclosure;
use crate::domain_computation::primary_graph::tests::fixture::live_account_query::LiveActivityEffect;
use crate::domain_computation::primary_graph::tests::fixture::live_account_query::LiveActivityEvent;
use crate::domain_computation::primary_graph::tests::fixture::live_account_query::LiveActivityEventBinding;
use crate::domain_computation::primary_graph::tests::fixture::Account;
use crate::domain_computation::primary_graph::tests::fixture::AccountAllActivity;
use crate::domain_computation::primary_graph::tests::fixture::AccountIdentity;
use crate::domain_computation::primary_graph::tests::fixture::Activity;
use crate::domain_computation::primary_graph::tests::fixture::ActivityIdentity;
use crate::domain_computation::primary_graph::tests::fixture::CapabilityDisclosureBinding;
use crate::domain_computation::primary_graph::tests::fixture::IdentityExecutionSchema;
use crate::domain_computation::primary_graph::tests::fixture::TouchAccountCapability;

worth_query_declaration::worth_query_disclosure_classification!(ForbiddenLiveIdentityDisclosure);

worth_query_declaration::worth_query_structured_value_binding!(NestedUnitResultBinding for () { identity: "worth.rust.unit" });

pub struct AccountIdentityParameter;
pub struct AccountIdentitySlot;
pub struct ActivitiesSlot;
pub struct ActivityIdentitySlot;

worth_query_declaration::worth_query_portable_type!(AccountIdentitySlot => "worth.query.test.execution.forbidden_live.account_identity_slot.v1");
worth_query_declaration::worth_query_portable_type!(ActivitiesSlot => "worth.query.test.execution.forbidden_live.activities_slot.v1");
worth_query_declaration::worth_query_portable_type!(ActivityIdentitySlot => "worth.query.test.execution.forbidden_live.activity_identity_slot.v1");

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForbiddenLiveIdentityResult;
worth_query_declaration::worth_query_portable_type!(ForbiddenLiveIdentityResult => "worth.query.test.execution.forbidden_live.result.v1");

worth_query_declaration::worth_query_structured_value_binding!(pub ForbiddenLiveScopeIdentityQueryParametersBinding for AccountSummaryParameters { identity: "AccountSummaryParameters" });
worth_query_declaration::worth_query_structured_value_binding!(pub ForbiddenLiveScopeIdentityQueryResultBinding for ForbiddenLiveIdentityResult { identity: "worth.query.test.execution.forbidden_live.result.v1" });
worth_query_application_query!(
    pub ForbiddenLiveScopeIdentityQuery for IdentityExecutionSchema,
    identity "ForbiddenLiveScopeIdentityQuery",
    parameters ForbiddenLiveScopeIdentityQueryParametersBinding,
    result ForbiddenLiveScopeIdentityQueryResultBinding,
    scope Account => "Account",
    name "forbidden_live_scope_identity"
);

worth_query_declaration::worth_query_structured_value_binding!(pub ForbiddenLiveTargetIdentityQueryParametersBinding for AccountSummaryParameters { identity: "AccountSummaryParameters" });
worth_query_declaration::worth_query_structured_value_binding!(pub ForbiddenLiveTargetIdentityQueryResultBinding for ForbiddenLiveIdentityResult { identity: "worth.query.test.execution.forbidden_live.result.v1" });
worth_query_application_query!(
    pub ForbiddenLiveTargetIdentityQuery for IdentityExecutionSchema,
    identity "ForbiddenLiveTargetIdentityQuery",
    parameters ForbiddenLiveTargetIdentityQueryParametersBinding,
    result ForbiddenLiveTargetIdentityQueryResultBinding,
    scope Account => "Account",
    name "forbidden_live_target_identity"
);

pub fn forbidden_live_scope_identity_definition() -> ApplicationQueryDefinitionBuilder<
    IdentityExecutionSchema,
    ForbiddenLiveScopeIdentityQuery,
    AccountSummaryParameters,
    ForbiddenLiveIdentityResult,
    Account,
> {
    definition::<ForbiddenLiveScopeIdentityQuery, ForbiddenLiveScopeIdentityCause>(
        ForbiddenLiveScopeIdentityQuery::reference(),
        influence_without_live_membership(),
        ApplicationQueryInfluenceContract::permit_all(),
    )
}

pub fn forbidden_live_target_identity_definition() -> ApplicationQueryDefinitionBuilder<
    IdentityExecutionSchema,
    ForbiddenLiveTargetIdentityQuery,
    AccountSummaryParameters,
    ForbiddenLiveIdentityResult,
    Account,
> {
    definition::<ForbiddenLiveTargetIdentityQuery, ForbiddenLiveTargetIdentityCause>(
        ForbiddenLiveTargetIdentityQuery::reference(),
        ApplicationQueryInfluenceContract::permit_all(),
        influence_without_live_membership(),
    )
}

pub fn forbidden_live_identity_parameters<
    Query: worth_query_declaration::facade::application_query::ApplicationQueryMarkerIdentity<
        IdentityExecutionSchema,
    >,
>() -> ApplicationQueryParameterSet<Query> {
    ApplicationQueryParameterSet::new()
        .bind(account_parameter::<Query>(), "account-1".to_owned())
        .expect("fixture account identity must encode")
}

pub fn definition<
    Query: worth_query_declaration::facade::application_query::ApplicationQueryMarkerIdentity<
            IdentityExecutionSchema,
        > + 'static,
    Cause,
>(
    reference: worth_query_declaration::facade::application_query::ApplicationQueryReference<
        IdentityExecutionSchema,
        Query,
        AccountSummaryParameters,
        ForbiddenLiveIdentityResult,
        Account,
    >,
    scope_influence: ApplicationQueryInfluenceContract,
    target_influence: ApplicationQueryInfluenceContract,
) -> ApplicationQueryDefinitionBuilder<
    IdentityExecutionSchema,
    Query,
    AccountSummaryParameters,
    ForbiddenLiveIdentityResult,
    Account,
>
where
    Query::ResultBinding: ApplicationStructuredValueBinding<Value = ForbiddenLiveIdentityResult>,
    Cause: ApplicationQueryLiveCauseBinding<
        IdentityExecutionSchema,
        Query,
        Account,
        Activity,
        ScopeIdentityBinding = StringApplicationValueBinding,
        TargetIdentityBinding = StringApplicationValueBinding,
    >,
{
    let activity = ApplicationQueryResultShapeBuilder::<
        IdentityExecutionSchema,
        Query,
        Activity,
        (),
        NestedUnitResultBinding,
    >::new(Activity::reference())
    .field(activity_identity::<Query>());
    let shape = ApplicationQueryResultShapeBuilder::<
        IdentityExecutionSchema,
        Query,
        Account,
        ForbiddenLiveIdentityResult,
        Query::ResultBinding,
    >::new(Account::reference())
    .field(account_identity::<Query>())
    .relation(activities::<Query>(), activity)
    .build();
    let disclosure = ApplicationQueryDisclosureContract::governed_by(
        ForbiddenLiveIdentityDisclosure,
        TouchAccountCapability::reference(),
    )
    .use_field_by(
        select_field::<_, _, _, String, _, _>(
            crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords,
            Account,
            crate::domain_computation::primary_graph::tests::fixture::AccountPolicy,
            "AccountIdentity",
        ),
        encoded_disclosure(CapabilityDisclosure::AccountActivity),
        scope_influence,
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
        target_influence,
    )
    .expect("record field contract")
    .disclose_field_by(
        account_identity::<Query>(),
        encoded_disclosure(CapabilityDisclosure::AccountActivity),
        ApplicationQueryInfluenceContract::permit_all(),
    )
    .disclose_relation_by(
        activities::<Query>(),
        encoded_disclosure(CapabilityDisclosure::AccountActivity),
        ApplicationQueryInfluenceContract::permit_all(),
    )
    .disclose_field_by(
        activity_identity::<Query>(),
        encoded_disclosure(CapabilityDisclosure::AccountActivity),
        ApplicationQueryInfluenceContract::permit_all(),
    );
    ApplicationQueryDefinitionBuilder::declare(reference)
        .root(Account::reference())
        .scope(Account::reference())
        .result_shape(shape)
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(disclosure)
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot().with_live())
        .public()
        .parameter(account_parameter::<Query>())
        .where_equal(
            select_field::<_, _, _, String, _, _>(
                crate::domain_computation::primary_graph::tests::fixture::ExecutionRecords,
                Account,
                crate::domain_computation::primary_graph::tests::fixture::AccountPolicy,
                "AccountIdentity",
            ),
            account_parameter::<Query>(),
        )
        .order_by(
            activity_identity::<Query>(),
            ApplicationQueryOrderingDirection::Ascending,
        )
        .continue_by(activities::<Query>())
        .live_by::<Activity, Cause>(account_identity::<Query>(), activity_identity::<Query>())
}

pub fn influence_without_live_membership() -> ApplicationQueryInfluenceContract {
    ApplicationQueryInfluenceContract::permit([
        ApplicationQueryObservableInfluence::RowPresence,
        ApplicationQueryObservableInfluence::Ordering,
        ApplicationQueryObservableInfluence::Pagination,
        ApplicationQueryObservableInfluence::Count,
        ApplicationQueryObservableInfluence::HistoricalMembership,
        ApplicationQueryObservableInfluence::Preview,
    ])
}

pub struct ForbiddenLiveScopeIdentityCause;
pub struct ForbiddenLiveTargetIdentityCause;
worth_query_declaration::worth_query_portable_type!(ForbiddenLiveScopeIdentityCause => "worth.query.test.execution.forbidden_live.scope_cause.v1");
worth_query_declaration::worth_query_portable_type!(ForbiddenLiveTargetIdentityCause => "worth.query.test.execution.forbidden_live.target_cause.v1");

macro_rules! live_cause {
    ($cause:ty, $query:ty) => {
        impl ApplicationQueryLiveCauseBinding<IdentityExecutionSchema, $query, Account, Activity>
            for $cause
        {
            type Effect = LiveActivityEffect;
            type PayloadBinding = LiveActivityEventBinding;
            type ScopeIdentityBinding = StringApplicationValueBinding;
            type TargetIdentityBinding = StringApplicationValueBinding;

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
    };
}

live_cause!(
    ForbiddenLiveScopeIdentityCause,
    ForbiddenLiveScopeIdentityQuery
);
live_cause!(
    ForbiddenLiveTargetIdentityCause,
    ForbiddenLiveTargetIdentityQuery
);

pub fn account_parameter<
    Query: worth_query_declaration::facade::application_query::ApplicationQueryMarkerIdentity<
        IdentityExecutionSchema,
    >,
>() -> ApplicationQueryParameterRef<Query, AccountIdentityParameter, StringApplicationValueBinding>
{
    ApplicationQueryParameterRef::from_query_identifier("account")
}

pub fn account_identity<
    Query: worth_query_declaration::facade::application_query::ApplicationQueryMarkerIdentity<
        IdentityExecutionSchema,
    >,
>() -> ApplicationQueryResultFieldRef<
    Query,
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

pub fn activity_identity<
    Query: worth_query_declaration::facade::application_query::ApplicationQueryMarkerIdentity<
        IdentityExecutionSchema,
    >,
>() -> ApplicationQueryResultFieldRef<
    Query,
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

pub fn activities<
    Query: worth_query_declaration::facade::application_query::ApplicationQueryMarkerIdentity<
        IdentityExecutionSchema,
    >,
>() -> ApplicationQueryResultRelationRef<
    Query,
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
