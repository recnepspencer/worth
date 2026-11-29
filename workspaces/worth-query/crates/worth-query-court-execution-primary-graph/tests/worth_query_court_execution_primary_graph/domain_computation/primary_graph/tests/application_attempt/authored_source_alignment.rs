//! Authored decision support across distinct Native assembly proposals.
use std::{cell::RefCell, ops::ControlFlow};
use worth_execution::ExecutionRequest;
use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::AppliedSourceAlignment;
use worth_relational::facade::{
    config::CascadeDeletePolicy,
    content::RelationalContentAttachments,
    identity::{EntityId, KindId, PartitionId},
    mvcc::{
        ManagedIndexParentReadFootprint, RelationalAuthoredCoupledCandidate,
        RelationalAuthoredCoupledProducerAssembly, RelationalCoupledAssemblyFailure,
    },
    runtime::RelationalAppliedCandidateReadIdentity as Image,
    schema::RelationalSchemaRegistry,
    symbols::ClientKey,
    transactions::{
        CreateIntent, EntityMutationIntent, EntitySpec, MutationIntent, UpdateEntityFieldsIntent,
        WorkerIntentBatch,
    },
};
use worth_testkit_relational::{
    aspect_storage::{
        aspect_key, field_key,
        publications::{
            begin_main_transaction, changed_entities, release_test_commit_snapshot,
            string_aspect_field_patch,
        },
        AspectSchemaFixture,
    },
    shared_relational_certification_test_execution_policy::serial_request,
};

struct RoundImages {
    suffix: EntityId,
    observed: RefCell<Option<(Image, Image)>>,
}

impl RelationalAuthoredCoupledProducerAssembly for RoundImages {
    fn assemble(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
    ) -> Result<ControlFlow<()>, RelationalCoupledAssemblyFailure> {
        let prefix = candidate
            .pin_source(execution)?
            .candidate_identity()
            .clone();
        candidate.append_authored_stage(
            execution,
            self.suffix,
            &RelationalContentAttachments::default(),
            vec![rename(self.suffix, "after-suffix")],
        )?;
        let after = candidate
            .pin_source(execution)?
            .candidate_identity()
            .clone();
        self.observed.replace(Some((prefix, after)));
        Ok(ControlFlow::Continue(()))
    }
}

fn rename(entity_id: EntityId, name: &str) -> WorkerIntentBatch {
    WorkerIntentBatch::new("rename").push(MutationIntent::Entity(
        EntityMutationIntent::UpdateFields(UpdateEntityFieldsIntent {
            entity_id,
            fields: string_aspect_field_patch([(aspect_key("name"), field_key("name"), name)])
                .into(),
        }),
    ))
}

#[test]
fn authored_prefix_rebinds_and_discards_previous_candidate_marks() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let mut runtime = AspectSchemaFixture::with_default_declared_aspects(
        CascadeDeletePolicy::RetainDanglingForAudit,
    )
    .build_runtime();
    let (_, installed) = runtime
        .prepare_initial_schema_installation()
        .unwrap()
        .install(RelationalSchemaRegistry::new())
        .unwrap()
        .issue_application_publication_owner();
    let mut seed = begin_main_transaction(&runtime);
    let mut entities = WorkerIntentBatch::new("alignment-sources");
    for name in ["prefix", "suffix"] {
        entities = entities.push(MutationIntent::Create(CreateIntent::Entity(EntitySpec {
            partition_id: PartitionId::main(),
            kind_id: KindId(1),
            client_key: ClientKey::raw(name),
            fields: string_aspect_field_patch([(aspect_key("name"), field_key("name"), name)]),
        })));
    }
    seed.push_batch(entities, execution.allocation_policy())
        .unwrap();
    let seeded = seed.commit(execution, &runtime).unwrap();
    let [source, suffix]: [EntityId; 2] = changed_entities(&seeded).try_into().unwrap();
    release_test_commit_snapshot(&runtime, &seeded);
    let basis = runtime
        .admit_branch_basis(&runtime.main_branch_identity())
        .unwrap();

    let prepare_round = || {
        let owners = runtime
            .readmit_edit_coupled_stage_owners(execution, &installed, &basis, source, &[suffix])
            .unwrap();
        let mut transaction = begin_main_transaction(&runtime);
        transaction
            .push_batch(
                rename(source, "after-prefix"),
                execution.allocation_policy(),
            )
            .unwrap();
        let bound = transaction
            .bind_authored_coupled_producers(&installed, owners, None)
            .unwrap();
        let capture = RoundImages {
            suffix,
            observed: RefCell::new(None),
        };
        drop(
            runtime
                .preparation_port()
                .prepare_authored_coupled_transaction(execution, bound, &capture)
                .unwrap()
                .expect("Native finished the unpublished assembly"),
        );
        capture.observed.into_inner().unwrap()
    };
    let (first, first_after) = prepare_round();
    let (second, second_after) = prepare_round();
    assert_ne!(first.qualification(), second.qualification());
    assert!(first_after.includes_assembly_prefix(&first));
    assert!(second_after.includes_assembly_prefix(&second));

    let footprint = ManagedIndexParentReadFootprint::default();
    let prefix = AppliedSourceAlignment::new("managed-source", source, footprint.clone(), None);
    assert!(!prefix.unchanged_between(&first, &first_after));
    assert!(prefix.replace_authored_prefix(&first));
    assert!(prefix.unchanged_between(&first, &first_after));
    prefix.mark_changed(&first_after);
    assert!(!prefix.unchanged_between(&first, &first_after));

    assert!(prefix.replace_authored_prefix(&second));
    assert!(prefix.unchanged_between(&second, &second_after));
    assert!(!prefix.unchanged_between(&first, &first_after));
    prefix.mark_changed(&second_after);
    assert!(!prefix.unchanged_between(&second, &second_after));
    assert!(prefix.replace_authored_prefix(&second));
    assert!(prefix.unchanged_between(&second, &second_after));

    let fixed =
        AppliedSourceAlignment::new("managed-source", source, footprint, Some(first.clone()));
    assert!(!fixed.replace_authored_prefix(&first));
    assert!(!fixed.replace_authored_prefix(&second));
    assert!(fixed.unchanged_between(&first, &first_after));
    assert!(!fixed.unchanged_between(&second, &second_after));
}
