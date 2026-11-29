//! Incoming-owner absence and presence invalidate only the genuine account entry.

use worth_query_declaration::facade::application_schema::fragment::select_field;
pub use crate::domain_computation::primary_graph::tests::application_query::derived_view::*;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountOwner;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::authorization_world_installation::AuthorizationWorld;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::OptionalAccountOwnerQuery;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::optional_account_owner_query::OptionalAccountOwnerResult;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::PublicAccountMembershipQuery;
pub use worth_query_execution::facade::domain_computation::WorthQueryApplicationOneShotResult;
pub use worth_query_execution::facade::domain_computation::WorthQueryApplicationQueryBatchAdmission as Batch;
pub use worth_query_execution::facade::domain_computation::WorthQueryManagedDerivedCollectionBatchRefreshDenial as BatchDenial;
pub use worth_query_execution::facade::domain_computation::WorthQueryManagedDerivedView;
pub use worth_query_execution::facade::domain_computation::WorthQueryManagedDerivedViewKey;
pub use std::num::NonZeroUsize;
pub use worth_relational::facade::identity::EntityId;
pub use worth_relational::facade::identity::PartitionId;
pub use worth_relational::facade::symbols::ClientKey;
pub use worth_relational::facade::transactions::CreateIntent;
pub use worth_relational::facade::transactions::DeleteRelationIntent;
pub use worth_relational::facade::transactions::EntityReference;
pub use worth_relational::facade::transactions::RelationMutationIntent;
pub use worth_relational::facade::transactions::RelationSpec;

#[derive(Eq, PartialEq)]
pub struct Owner(Option<EntityId>);
impl WorthQueryManagedDerivedValue for Owner {
    fn retained_bytes(&self) -> usize {
        0
    }
}

pub fn batch(world: &AuthorizationWorld) -> Batch {
    let query = world
        .application
        .installed_schema()
        .certification_query(OptionalAccountOwnerQuery::reference())
        .unwrap();
    world
        .application
        .application_query_batch_from_installed_reads(&[world
            .application
            .plan_installed_query_batch_reads(
                &query,
                2,
                NonZeroUsize::new(query.read_graph().maximum_result_count())
                    .expect("the fixture uses a nonzero installed query result contract"),
            )
            .unwrap()])
        .unwrap()
}

pub enum Read {
    Ordinary(
        WorthQueryApplicationOneShotResult<OptionalAccountOwnerQuery, OptionalAccountOwnerResult>,
    ),
    Batched(
        worth_query_execution::facade::domain_computation::WorthQueryApplicationBatchResult<
            OptionalAccountOwnerQuery,
            OptionalAccountOwnerResult,
        >,
    ),
}

impl Read {
    pub fn ordinary(
        self,
    ) -> WorthQueryApplicationOneShotResult<OptionalAccountOwnerQuery, OptionalAccountOwnerResult>
    {
        match self {
            Self::Ordinary(result) => result,
            Self::Batched(_) => unreachable!("ordinary caller"),
        }
    }
    pub fn batched(
        self,
    ) -> worth_query_execution::facade::domain_computation::WorthQueryApplicationBatchResult<
        OptionalAccountOwnerQuery,
        OptionalAccountOwnerResult,
    > {
        match self {
            Self::Batched(result) => result,
            Self::Ordinary(_) => unreachable!("batch caller"),
        }
    }
}

pub fn read(
    phase_custody: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<'_>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    world: &AuthorizationWorld,
    batch: Option<&Batch>,
) -> Read {
    let request = live_scope();
    let external = world.authenticate("alice", Duration::from_secs(60), &request);
    let selected = world.selected_product(&(phase_custody).test_host_request_for_test());
    let principal = selected
        .resolve_authenticated_principal(
            phase_custody,
            &world.binding,
            &external,
            &request,
            WorthQueryPrincipalResolutionMode::Ordinary,
        )
        .unwrap();
    let scope = selected
        .resolve_entity(
            phase_custody,
            select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
            "open".to_owned(),
            &request,
            WorthQueryPrincipalResolutionMode::Ordinary,
        )
        .unwrap();
    let query = world
        .application
        .installed_schema()
        .certification_query(OptionalAccountOwnerQuery::reference())
        .unwrap();
    let access = WorthQueryApplicationQueryAccessContext::new(&principal, &scope);
    let (application, product, basis) = selected.into_parts_for_test();
    let plan = application
        .admit_application_query_for_test(execution,
            &query,
            &access,
            ApplicationQueryParameterSet::new(),
            worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_query::controls::WorthQueryApplicationQueryControls::product_one_shot_for_test(product.retained_clone_for_test(), basis, NonZeroUsize::new(query.read_graph().maximum_result_count()).expect("the fixture uses a nonzero installed query result contract"), &request),
        )
        .unwrap();
    match batch {
        Some(batch) => Read::Batched(
            world
                .application
                .execute_application_query_one_shot_in_batch(phase_custody, plan, batch)
                .unwrap(),
        ),
        None => Read::Ordinary(
            world
                .application
                .execute_application_query_one_shot(phase_custody, plan)
                .unwrap(),
        ),
    }
}

pub fn refresh(
    phase_custody: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<'_>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    world: &AuthorizationWorld,
    view: &WorthQueryManagedDerivedView<PublicAccountMembershipQuery, Owner>,
    key: &WorthQueryManagedDerivedViewKey,
) -> std::sync::Arc<Owner> {
    let request = live_scope();
    let external = world.authenticate("alice", Duration::from_secs(60), &request);
    let selected = world.selected_product(&(phase_custody).test_host_request_for_test());
    let principal = selected
        .resolve_authenticated_principal(
            phase_custody,
            &world.binding,
            &external,
            &request,
            WorthQueryPrincipalResolutionMode::Ordinary,
        )
        .unwrap();
    let scope = selected
        .resolve_entity(
            phase_custody,
            select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
            "open".to_owned(),
            &request,
            WorthQueryPrincipalResolutionMode::Ordinary,
        )
        .unwrap();
    let query = world
        .application
        .installed_schema()
        .certification_query(OptionalAccountOwnerQuery::reference())
        .unwrap();
    let access = WorthQueryApplicationQueryAccessContext::new(&principal, &scope);
    let (application, product, basis) = selected.into_parts_for_test();
    let plan = application
        .admit_application_query_for_test(execution,
            &query,
            &access,
            ApplicationQueryParameterSet::new(),
            worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_query::controls::WorthQueryApplicationQueryControls::product_one_shot_for_test(product.retained_clone_for_test(), basis, NonZeroUsize::new(query.read_graph().maximum_result_count()).expect("the fixture uses a nonzero installed query result contract"), &request),
        )
        .unwrap();
    world
        .application
        .refresh_managed_derived_collection_pair_entry_in_batch(
            execution,
            view,
            &product,
            key,
            plan,
            &batch(world),
            |_, batch| {
                Ok::<_, BatchDenial>(read(phase_custody, execution, world, Some(batch)).batched())
            },
            |row| row.account,
            |row| row.account,
            |_, row| Owner(row.owner),
        )
        .unwrap()
}

#[path = "membership/mod.rs"]
pub mod membership;
#[path = "optional_owner_removal_and_insertion_refresh_at_the_real_current/mod.rs"]
pub mod optional_owner_removal_and_insertion_refresh_at_the_real_current;
