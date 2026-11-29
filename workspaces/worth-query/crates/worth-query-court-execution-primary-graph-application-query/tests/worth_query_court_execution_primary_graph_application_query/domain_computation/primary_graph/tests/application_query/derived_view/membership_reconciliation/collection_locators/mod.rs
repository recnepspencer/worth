//! Installed collection fields whose revisions govern membership and labels.
use super::AccountStatus;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::{Account, AccountPolicy, ExecutionRecords};
use worth_query_declaration::facade::application_schema::fragment::select_field;
use crate::domain_computation::primary_graph::tests::application_query::derived_view::membership_reconciliation::*;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::authorization_world_installation::AuthorizationWorld;

pub fn membership_and_label(
    world: &AuthorizationWorld,
) -> (AspectFieldLocator, AspectFieldLocator) {
    let graph = (*world.application.runtime_for_test())
        .primary_graph_for_test()
        .unwrap();
    let tag_field = select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountMembership, "AccountMembershipTag");
    let tag_locator = (*graph.layout_for_test())
        .field_locator_for_test(tag_field.entity(), tag_field.aspect(), tag_field.field())
        .unwrap()
        .clone();
    let label_field = select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountLabel");
    let label_locator = (*graph.layout_for_test())
        .field_locator_for_test(
            label_field.entity(),
            label_field.aspect(),
            label_field.field(),
        )
        .unwrap()
        .clone();
    (tag_locator, label_locator)
}

pub(super) fn account_status() -> AccountStatus {
    select_field(ExecutionRecords, Account, AccountPolicy, "AccountStatus")
}
