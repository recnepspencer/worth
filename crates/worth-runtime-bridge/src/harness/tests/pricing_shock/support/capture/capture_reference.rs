use super::*;

use super::super::relational_provenance::{
    corrupt_provenance, provenance_aspects, provenance_values,
};
use super::super::route_and_runtime::pricing_aspect;
use super::capture_lifecycle::update_component;
use crate::harness::fixtures::RelationalFixture;
use crate::relational_source::relational_test_support::{
    aspect_key, changed_entities, field_key, fork_branch, single_string_aspect_field_patch,
    test_owner_begin_transaction_for_branch, AspectSchemaFixture, ENTITY_KIND,
};
use worth_execution::{ExecutionAllocationPolicy, ExecutionRequest};
use worth_relational::facade::{
    history::BranchId,
    identity::{EntityId, PartitionId},
    symbols::ClientKey,
    transactions::{CreateIntent, EntitySpec, MutationIntent, WorkerIntentBatch},
};

impl RelationalPricing {
    pub fn new(execution: ExecutionRequest<'_, '_>, steel: i64, rubber: i64, shock: i64) -> Self {
        Self::publish(execution, [(steel, None), (rubber, None), (shock, None)])
    }

    pub fn reference(
        execution: ExecutionRequest<'_, '_>,
        scenario: &GeneratedPricingScenario,
        corrupt_shock: Option<(&str, String)>,
    ) -> Self {
        let mut shock = provenance_values(&scenario.commit_attributions["commit:rubber-shock"]);
        if let Some((field, value)) = corrupt_shock {
            corrupt_provenance(&mut shock, field, value);
        }
        Self::publish(
            execution,
            [
                (scenario.main_steel_cost, None),
                (
                    scenario.main_rubber_cost,
                    Some(provenance_values(
                        &scenario.commit_attributions["commit:rubber-main"],
                    )),
                ),
                (scenario.speculative_rubber_cost, Some(shock)),
            ],
        )
    }

    fn publish(
        execution: ExecutionRequest<'_, '_>,
        [steel, rubber, shock]: [(i64, Option<[String; 7]>); 3],
    ) -> Self {
        let main = BranchId("main".to_owned());
        let branch = BranchId("pricing-shock".to_owned());
        let native = RelationalFixture::attach(
            AspectSchemaFixture {
                entity_aspects: std::iter::once(pricing_aspect())
                    .chain(provenance_aspects())
                    .collect(),
                ..AspectSchemaFixture::default()
            }
            .build_runtime(),
            "pricing",
        );
        let runtime = &native.runtime;
        let source = &native.source;
        let steel_id = create_component(execution, &native, &main, "steel");
        let rubber_id = create_component(execution, &native, &main, "rubber");

        let steel_commit = update_component(execution, &native, &main, steel_id, steel);
        let main_identity = runtime.branch_identity(&main).unwrap();
        let (_, basis) = source.observe_branch_basis(&main_identity).unwrap();
        let steel_observation = source.retain_branch_basis_for_bridge(&basis).unwrap();

        let rubber_commit = update_component(execution, &native, &main, rubber_id, rubber);
        let (_, main_basis) = source.observe_branch_basis(&main_identity).unwrap();
        let main_head = source
            .bind_branch_head_basis_for_bridge(&main_basis)
            .unwrap();
        fork_branch(&execution, runtime, branch.clone(), &main);

        let shock_commit = update_component(execution, &native, &branch, rubber_id, shock);
        let shock_identity = runtime.branch_identity(&branch).unwrap();
        let (_, shock_basis) = source.observe_branch_basis(&shock_identity).unwrap();
        let shock_head = source
            .bind_branch_head_basis_for_bridge(&shock_basis)
            .unwrap();

        Self {
            native,
            steel: steel_id,
            rubber: rubber_id,
            steel_commit: TruthCommitIdentity::from_relational_commit_id(
                steel_commit.commit.commit_id.0,
            ),
            rubber_commit: TruthCommitIdentity::from_relational_commit_id(
                rubber_commit.commit.commit_id.0,
            ),
            shock_commit: TruthCommitIdentity::from_relational_commit_id(
                shock_commit.commit.commit_id.0,
            ),
            steel_observation,
            main_head,
            shock_head,
        }
    }
}

fn create_component(
    execution: ExecutionRequest<'_, '_>,
    native: &RelationalFixture,
    branch: &BranchId,
    name: &str,
) -> EntityId {
    let runtime = &native.runtime;
    let mut tx = test_owner_begin_transaction_for_branch(runtime, branch.clone());
    tx.push_batch(
        WorkerIntentBatch::new(name).push(MutationIntent::Create(CreateIntent::Entity(
            EntitySpec {
                partition_id: PartitionId::main(),
                kind_id: ENTITY_KIND,
                client_key: ClientKey::raw(name),
                fields: single_string_aspect_field_patch(aspect_key("cost"), field_key("usd"), "0"),
            },
        ))),
        ExecutionAllocationPolicy::SystemAllocation,
    )
    .unwrap();
    changed_entities(&tx.commit(&execution, runtime).unwrap())[0]
}
