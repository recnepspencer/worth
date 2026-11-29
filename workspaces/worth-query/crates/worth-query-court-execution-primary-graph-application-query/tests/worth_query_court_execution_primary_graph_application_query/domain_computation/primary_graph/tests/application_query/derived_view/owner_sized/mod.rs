//! Real census growth retains clean entry custody without a caller size gate.
use worth_query_declaration::facade::application_schema::fragment::select_field;
use crate::domain_computation::primary_graph::tests::application_query::derived_view::*;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountOwner;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::OwnerMembersQuery;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::owner_members_query::OwnerMembersResult;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::PublicScopedAccountSummaryQuery;
use std::num::NonZeroUsize;
use std::sync::Arc;
use worth_foundational::{
    DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
};
use worth_query_execution::court_doors_for_test::domain_computation::execution_runtime::product_world::resources::product_world_resources_for_test;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::{
    authorization_world_installation::{
        install_authorization_world_with_product_resources, AuthorizationWorldSpec,
    },
    world_installation::standard_spec,
    Account, AccountIdentity, AccountMembershipTag,
};
use worth_relational::facade::identity::PartitionId;
use worth_relational::facade::symbols::ClientKey;
use worth_relational::facade::transactions::CreateIntent;
use worth_relational::facade::transactions::EntityReference;
use worth_relational::facade::transactions::RelationSpec;
use worth_runtime_bridge::facade::observe_scoped_recipe_edits_for_test;

mod census_population;

#[derive(Eq, PartialEq)]
pub struct ImageLabel {
    pub label: String,
    pub charge: usize,
}
impl WorthQueryManagedDerivedValue for ImageLabel {
    fn retained_bytes(&self) -> usize {
        self.charge
    }
}

#[test]
fn owner_sized_image_grows_from_actual_census_and_preserves_clean_arcs() {
    let spec = AuthorizationWorldSpec {
        owner_bindings: &[],
        ..standard_spec()
    };
    // The reconstruction request funds both real entry reads for all 100 members.
    let policy = ExecutionRequestPolicy::new(
        ExecutionPosture::Serial,
        DeterminismContract::CanonicalBitwise,
        ExecutionBudget::new(NonZeroUsize::MIN, None, Some(80_000_000)),
    );
    let funding = product_world_resources_for_test(spec.admission_clock.clone())
        .with_execution_policy(policy);
    let world = install_authorization_world_with_product_resources(spec, funding);
    let request = live_scope();
    let external = world.authenticate("alice", Duration::from_secs(60), &request);
    let query = world
        .application
        .installed_schema()
        .certification_query(OwnerMembersQuery::reference())
        .unwrap();
    let entry = world
        .application
        .installed_schema()
        .certification_query(PublicScopedAccountSummaryQuery::reference())
        .unwrap();
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            let borrowed_execution = host_custody.borrowed_request_for_test();
            let request_execution = &borrowed_execution;
            let resolve = |label: &str| {
                world
                    .selected_product(
                        &(host_custody.phase_for_application_for_test(&world.application))
                            .test_host_request_for_test(),
                    )
                    .resolve_entity(
                        &host_custody.phase_for_application_for_test(&world.application),
                        select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountLabel"),
                        label.to_owned(),
                        &request,
                        WorthQueryPrincipalResolutionMode::Ordinary,
                    )
                    .unwrap()
            };
            let primary = resolve("primary");
            let secondary = resolve("secondary");
            let owner = world
                .selected_product(
                    &(host_custody.phase_for_application_for_test(&world.application)).test_host_request_for_test(),
                )
                .resolve_entity(
                    &host_custody.phase_for_application_for_test(&world.application),
                    select_field::<_, _, _, u64, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::PrincipalRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Principal, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::PrincipalIdentity, "PrincipalIdentityField"),
                    1_u64,
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let graph = (*world.application.runtime_for_test()).primary_graph_for_test().unwrap();
            let kind = *(*graph
                .layout_for_test())
                .relation(AccountOwner::reference().name())
                .unwrap()
                .kind_for_test();
            let bind = |account, key| {
                worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::product_publication::publish_relational_mutation(
                    &host_custody.borrowed_request_for_test(),
                    &world,
                    WorkerIntentBatch::new("actual-census-member").push(MutationIntent::Create(
                        CreateIntent::Relation(RelationSpec {
                            partition_id: PartitionId::main(),
                            kind_id: kind,
                            client_key: ClientKey::raw(key),
                            source: EntityReference::Existing(owner.entity_id_for_test()),
                            target: EntityReference::Existing(account),
                            fields: AspectFieldPatch::default(),
                        }),
                    )),
                );
            };
            bind(primary.entity_id_for_test(), "first-owner-member");
            let layout = graph.layout_for_test();
            let account_kind = layout
                .entity_kind_for_test(Account::reference().name())
                .unwrap();
            macro_rules! field {
                ($marker:ty, $value:expr) => {{
                    let field = <$marker>::at(stringify!($marker));
                    (
                        layout.field_locator_for_test(field.entity(), field.aspect(), field.field())
                            .unwrap()
                            .clone(),
                        StringApplicationValueBinding::encode($value).unwrap(),
                    )
                }};
            }
            census_population::add_members(
                request_execution,
                &world,
                owner.entity_id_for_test(),
                kind,
                account_kind,
                |label| {
                    AspectFieldPatch::from(BTreeMap::from([
                        field!(AccountIdentity, label),
                        field!(AccountStatus, label),
                        field!(AccountLabel, label),
                        field!(AccountMembershipTag, &"open".to_owned()),
                    ]))
                },
            );
            let selected = world.selected_product(
                &(host_custody.phase_for_application_for_test(&world.application)).test_host_request_for_test(),
            );
            let view = world
                .application
                .open_owner_sized_managed_derived_collection_pair(
                    "owner-sized-census",
                    &query,
                    &entry,
                    &entry,
                    selected.product(),
                )
                .unwrap();
            let read_census = || {
                let current = world.selected_product(
                    &(host_custody.phase_for_application_for_test(&world.application)).test_host_request_for_test(),
                );
                let principal = current
                    .resolve_authenticated_principal(
                        &host_custody.phase_for_application_for_test(&world.application),
                        &world.binding,
                        &external,
                        &request,
                        WorthQueryPrincipalResolutionMode::Ordinary,
                    )
                    .unwrap();
                let scope = current
                    .resolve_entity(
                        &host_custody.phase_for_application_for_test(&world.application),
                        select_field::<_, _, _, u64, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::PrincipalRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Principal, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::PrincipalIdentity, "PrincipalIdentityField"),
                        1_u64,
                        &request,
                        WorthQueryPrincipalResolutionMode::Ordinary,
                    )
                    .unwrap();
                let access = WorthQueryApplicationQueryAccessContext::new(&principal, &scope);
                world
                    .application
                    .execute_application_query_one_shot(
                        &host_custody.phase_for_application_for_test(&world.application),
                        current
                            .admit_application_query(
                                &host_custody.phase_for_application_for_test(&world.application),
                                &query,
                                &access,
                                ApplicationQueryParameterSet::new(),
                                current_controls(&request),
                            )
                            .unwrap(),
                    )
                    .unwrap()
            };
            let read_entry = |label: &str| {
                let current = world.selected_product(
                    &(host_custody.phase_for_application_for_test(&world.application)).test_host_request_for_test(),
                );
                let principal = current
                    .resolve_authenticated_principal(
                        &host_custody.phase_for_application_for_test(&world.application),
                        &world.binding,
                        &external,
                        &request,
                        WorthQueryPrincipalResolutionMode::Ordinary,
                    )
                    .unwrap();
                let scope = resolve(label);
                let access = WorthQueryApplicationQueryAccessContext::new(&principal, &scope);
                world
                    .application
                    .execute_application_query_one_shot(
                        &host_custody.phase_for_application_for_test(&world.application),
                        current
                            .admit_application_query(
                                &host_custody.phase_for_application_for_test(&world.application),
                                &entry,
                                &access,
                                ApplicationQueryParameterSet::new(),
                                current_controls(&request),
                            )
                            .unwrap(),
                    )
                    .map_err(|error| panic!("census entry query for {label} failed: {error:?}"))
            };
            // Native IDs and labels both come from the actual declared owner adjacency.
            let members = |row: &OwnerMembersResult| row.members.clone();
            let census = read_census();
            assert_eq!(census.rows().len(), 1);
            assert_eq!(census.rows()[0].members.len(), 100);
            let keys = world
                .application
                .reconstruct_managed_derived_collection_pair_lazy(
                    &host_custody.phase_for_application_for_test(&world.application),
                    &view,
                    selected.product(),
                    &census,
                    members,
                    |label: &String| read_entry(label),
                    |row| read_entry(row.label()),
                    |row| row.label().to_owned(),
                    |row| row.label().to_owned(),
                    |_, row| ImageLabel {
                        label: row.label().to_owned(),
                        charge: row.label().len(),
                    },
                )
                .unwrap();
            let primary_key = keys
                .iter()
                .find(|key| key.root() == primary.entity_id_for_test())
                .unwrap();
            let before = world
                .application
                .observe_managed_derived_view(&view)
                .unwrap();
            let original = keys
                .iter()
                .map(|key| (key, before.get(key).unwrap().unwrap()))
                .collect::<Vec<_>>();
            let quote = before.storage_quote().unwrap();
            assert_eq!(quote.entries(), 100);

            let prepared = graph.managed_derived_views_for_test().prepare_publication_for_test(
                publication_basis(selected.product()),
                &[ViewChange::Adjacency(owner.entity_id_for_test(), kind, 0)],
                100_000,
            );
            bind(secondary.entity_id_for_test(), "second-owner-member");
            let after = world.selected_product(
                &(host_custody.phase_for_application_for_test(&world.application)).test_host_request_for_test(),
            );
            prepared.apply(after.product().selected_commit());
            let census = read_census();
            assert_eq!(census.rows().len(), 1);
            assert_eq!(census.rows()[0].members.len(), 101);
            // A consumer's oversized logical payload quote must refuse the complete
            // image before installation. It does not require an enormous allocation.
            let refusal = world
                .application
                .reconcile_managed_derived_collection_pair_lazy(
                    &view,
                    after.product(),
                    &census,
                    members,
                    |label: &String| read_entry(label),
                    |row| read_entry(row.label()),
                    |row| row.label().to_owned(),
                    |row| row.label().to_owned(),
                    |_, row| ImageLabel {
                        label: row.label().to_owned(),
                        charge: usize::MAX,
                    },
                )
                .err();
            assert_eq!(
                refusal,
                Some(WorthQueryManagedDerivedViewDenial::RetainedBytesExceeded)
            );
            let refused = world
                .application
                .observe_managed_derived_view(&view)
                .unwrap();
            assert_eq!(refused.storage_quote().unwrap(), quote);
            assert_eq!(
                refused.get(primary_key).err(),
                Some(WorthQueryManagedDerivedViewDenial::MembershipReconciliationRequired)
            );
            assert!(original.iter().any(|(key, value)| {
                *key == primary_key && value.label == "primary"
            }));
            let mut new_reads = 0;
            let (reconciled, edits) = observe_scoped_recipe_edits_for_test(|| {
                world
                    .application
                    .reconcile_managed_derived_collection_pair_lazy(
                        &view,
                        after.product(),
                        &census,
                        members,
                        |label: &String| {
                            new_reads += 1;
                            read_entry(label)
                        },
                        |row| read_entry(row.label()),
                        |row| row.label().to_owned(),
                        |row| row.label().to_owned(),
                        |_, row| ImageLabel {
                            label: row.label().to_owned(),
                            charge: row.label().len(),
                        },
                    )
                    .unwrap()
            });
            assert_eq!((edits.inserted, edits.removed, edits.settled), (1, 0, 1));
            assert_eq!(new_reads, 1);
            assert_eq!(reconciled.retained_entries(), 100);
            assert_eq!(reconciled.refreshed_entries(), 1);
            let current = world
                .application
                .observe_managed_derived_view(&view)
                .unwrap();
            assert!(original.iter().all(|(key, value)| {
                Arc::ptr_eq(value, &current.get(key).unwrap().unwrap())
            }));
            let grown = current.storage_quote().unwrap();
            assert_eq!(grown.entries(), 101);

            assert_eq!(
                before.storage_quote().err(),
                Some(WorthQueryManagedDerivedViewDenial::StaleSource)
            );
            assert_eq!(
                reconciled
                    .keys()
                    .iter()
                    .filter(|key| key.root() == secondary.entity_id_for_test())
                    .count(),
                1
            );
        })
        .expect("the fixture block owns its installed host call")
}
