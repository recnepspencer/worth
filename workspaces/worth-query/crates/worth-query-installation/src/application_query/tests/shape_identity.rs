use worth_query_declaration::facade::application_query::{
    ApplicationQueryBasisSupport, ApplicationQueryCardinality, ApplicationQueryDefinitionBuilder,
    ApplicationQueryDisclosureContract, ApplicationQueryLaneEligibility, ApplicationQueryReference,
    ApplicationQueryResultFieldRef, ApplicationQueryResultRelationRef,
    ApplicationQueryResultShapeBuilder, ForwardResultTraversal, ManyResults,
};
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_declaration::{
    worth_query_application_query, worth_query_portable_type, worth_query_structured_value_binding,
};

use super::{
    installed_schema, Account, AccountActivity, AccountId, Activity, ActivityKind,
    ActivityQueryResult, ActivityQueryResultBinding, ActivitySequence, ActivityStatus,
    QueryTestSchema,
};

pub(in crate::application_query) struct GroupedOneParameters;
pub(in crate::application_query) struct GroupedTwoParameters;
struct FirstKindSlot;
struct FirstSequenceSlot;
struct SecondSequenceSlot;
struct SecondStatusSlot;
struct AccountIdSlot;
struct FirstRelationSlot;
struct SecondRelationSlot;

worth_query_portable_type!(FirstKindSlot => "worth.query.test.installation.shape.first-kind.v1");
worth_query_portable_type!(FirstSequenceSlot => "worth.query.test.installation.shape.first-sequence.v1");
worth_query_portable_type!(SecondSequenceSlot => "worth.query.test.installation.shape.second-sequence.v1");
worth_query_portable_type!(SecondStatusSlot => "worth.query.test.installation.shape.second-status.v1");
worth_query_portable_type!(AccountIdSlot => "worth.query.test.installation.shape.account-id.v1");
worth_query_portable_type!(FirstRelationSlot => "worth.query.test.installation.shape.first-relation.v1");
worth_query_portable_type!(SecondRelationSlot => "worth.query.test.installation.shape.second-relation.v1");
worth_query_structured_value_binding!(
    pub(in crate::application_query) GroupedOneParametersBinding for GroupedOneParameters { identity: "GroupedOneParameters" }
);
worth_query_structured_value_binding!(
    pub(in crate::application_query) GroupedTwoParametersBinding for GroupedTwoParameters { identity: "GroupedTwoParameters" }
);
worth_query_structured_value_binding!(
    GroupedNestedResultBinding for () { identity: "worth.rust.unit" }
);

worth_query_application_query!(
    pub(in crate::application_query) GroupedOneQuery for QueryTestSchema,
    identity "GroupedOneQuery",
    parameters GroupedOneParametersBinding,
    result ActivityQueryResultBinding,
    scope Account => "Account",
    name "grouped_one"
);
worth_query_application_query!(
    pub(in crate::application_query) GroupedTwoQuery for QueryTestSchema,
    identity "GroupedTwoQuery",
    parameters GroupedTwoParametersBinding,
    result ActivityQueryResultBinding,
    scope Account => "Account",
    name "grouped_two"
);

pub(in crate::application_query) fn grouped_one_definition() -> ApplicationQueryDefinitionBuilder<
    QueryTestSchema,
    GroupedOneQuery,
    GroupedOneParameters,
    ActivityQueryResult,
    Account,
> {
    grouped_shape_definition(GroupedOneQuery::reference(), true)
}

pub(in crate::application_query) fn grouped_two_definition() -> ApplicationQueryDefinitionBuilder<
    QueryTestSchema,
    GroupedTwoQuery,
    GroupedTwoParameters,
    ActivityQueryResult,
    Account,
> {
    grouped_shape_definition(GroupedTwoQuery::reference(), false)
}

#[test]
fn installed_identity_preserves_which_nested_branch_owns_each_field() {
    let schema = installed_schema();
    let one_then_two = schema
        .certification_query(GroupedOneQuery::reference())
        .unwrap();
    let two_then_one = schema
        .certification_query(GroupedTwoQuery::reference())
        .unwrap();

    assert_eq!(one_then_two.read_graph().maximum_traversal_depth(), 1);
    assert_eq!(two_then_one.read_graph().maximum_traversal_depth(), 1);
    assert_ne!(
        one_then_two.read_graph().digest(),
        two_then_one.read_graph().digest()
    );
}

fn grouped_shape_definition<Query, Parameters>(
    reference: ApplicationQueryReference<
        QueryTestSchema,
        Query,
        Parameters,
        ActivityQueryResult,
        Account,
    >,
    split_after_first: bool,
) -> ApplicationQueryDefinitionBuilder<
    QueryTestSchema,
    Query,
    Parameters,
    ActivityQueryResult,
    Account,
>
where
    Query: worth_query_declaration::facade::application_query::ApplicationQueryMarkerIdentity<
        QueryTestSchema,
        ResultBinding = ActivityQueryResultBinding,
    >,
{
    let first = ApplicationQueryResultShapeBuilder::<
        QueryTestSchema,
        Query,
        Activity,
        (),
        GroupedNestedResultBinding,
    >::new(Activity::reference())
    .field(
        ApplicationQueryResultFieldRef::<Query, FirstKindSlot, _, _>::new(
            "kind",
            select_field::<_, _, _, u64, _, _>(
                QueryTestSchema,
                Activity,
                super::ActivityFacts,
                "ActivityKind",
            ),
        ),
    );
    let first = if split_after_first {
        first
    } else {
        first.field(ApplicationQueryResultFieldRef::<
            Query,
            FirstSequenceSlot,
            _,
            _,
        >::new(
            "sequence",
            select_field::<_, _, _, u64, _, _>(
                QueryTestSchema,
                Activity,
                super::ActivityFacts,
                "ActivitySequence",
            ),
        ))
    };
    let second = ApplicationQueryResultShapeBuilder::<
        QueryTestSchema,
        Query,
        Activity,
        (),
        GroupedNestedResultBinding,
    >::new(Activity::reference());
    let second = if split_after_first {
        second
            .field(ApplicationQueryResultFieldRef::<
                Query,
                SecondSequenceSlot,
                _,
                _,
            >::new(
                "sequence",
                select_field::<_, _, _, u64, _, _>(
                    QueryTestSchema,
                    Activity,
                    super::ActivityFacts,
                    "ActivitySequence",
                ),
            ))
            .field(ApplicationQueryResultFieldRef::<
                Query,
                SecondStatusSlot,
                _,
                _,
            >::new(
                "status",
                select_field::<_, _, _, u64, _, _>(
                    QueryTestSchema,
                    Activity,
                    super::ActivityFacts,
                    "ActivityStatus",
                ),
            ))
    } else {
        second.field(ApplicationQueryResultFieldRef::<
            Query,
            SecondStatusSlot,
            _,
            _,
        >::new(
            "status",
            select_field::<_, _, _, u64, _, _>(
                QueryTestSchema,
                Activity,
                super::ActivityFacts,
                "ActivityStatus",
            ),
        ))
    };
    let shape = ApplicationQueryResultShapeBuilder::<
        QueryTestSchema,
        Query,
        Account,
        ActivityQueryResult,
        ActivityQueryResultBinding,
    >::new(Account::reference())
    .field(
        ApplicationQueryResultFieldRef::<Query, AccountIdSlot, _, _>::new(
            "account_id",
            select_field::<_, _, _, u64, _, _>(
                QueryTestSchema,
                Account,
                super::AccountFacts,
                "AccountId",
            ),
        ),
    )
    .relation(
        ApplicationQueryResultRelationRef::<
            Query,
            FirstRelationSlot,
            _,
            _,
            _,
            _,
            ForwardResultTraversal,
            ManyResults,
        >::forward_many("first", AccountActivity::reference()),
        first,
    )
    .relation(
        ApplicationQueryResultRelationRef::<
            Query,
            SecondRelationSlot,
            _,
            _,
            _,
            _,
            ForwardResultTraversal,
            ManyResults,
        >::forward_many("second", AccountActivity::reference()),
        second,
    )
    .build();
    ApplicationQueryDefinitionBuilder::declare(reference)
        .root(Account::reference())
        .scope(Account::reference())
        .result_shape(shape)
        .cardinality(ApplicationQueryCardinality::Many)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public()
}
