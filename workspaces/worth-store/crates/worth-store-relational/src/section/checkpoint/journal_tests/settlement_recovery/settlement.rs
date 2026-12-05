//! Two carried sources publish outputs beside an authored edit of a third source.
use super::*;
use std::ops::ControlFlow;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_proof::{
    InstalledReferenceMoveOwner, ReferenceMoveAbilities, ReferenceMoveDecision, ReferenceMoveKind,
    ReferenceMoveScope,
};
use worth_relational::facade::{
    branch::AdmittedRelationalBranchBasis,
    content::RelationalContentAttachments,
    identity::EntityId,
    mvcc::{
        RelationalAuthoredCoupledCandidate, RelationalAuthoredCoupledProducerAssembly,
        RelationalCoupledAssemblyFailure, RelationalCoupledProducerPosture,
        RequiredOutputProducingImplementation, RequiredOutputPublication,
        RequiredOutputRolePosture, RequiredOutputRoleTarget,
    },
    symbols::ClientKey,
    transactions::{
        AspectFieldPatch, CreatedEntityRef, EntityMutationIntent, EntityReference,
        UpdateEntityFieldsIntent,
    },
};

pub(super) fn publish(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    owner: &InstalledApplicationPublicationOwner,
    installed: &RelationalInstalledApplicationPublicationAuthority,
) -> (CommitId, [(EntityId, CommitId); 3]) {
    let main = runtime.main_branch_identity();
    let edited = create_on(execution, runtime, &BranchId("main".into()), "main-source");
    let prior = {
        let (_, before) = runtime.observe_branch(&main).unwrap();
        let key = "previous-output";
        let publication = output(
            execution,
            runtime,
            &before,
            owner,
            installed,
            &meaning(edited),
            key,
        );
        let mut tx = runtime
            .begin_branch_transaction(&before, RelationalTransactionIntent::ordinary())
            .unwrap();
        tx.push_batch(create(ClientKey::raw(key)), execution.allocation_policy())
            .unwrap();
        let proposal = tx
            .validate(execution, runtime)
            .unwrap()
            .bind_required_output_publication(installed, publication)
            .unwrap();
        let candidate = runtime
            .prepare_validated_proposal(execution, proposal)
            .unwrap();
        let RelationalPublicationOutcome::Performed(performed) = runtime
            .publication_port()
            .compare_and_publish(execution, candidate)
        else {
            panic!("publish the edited source's original output")
        };
        let result = runtime.settle_performed_publication(performed).unwrap();
        let prior = result.semantic_result().receipt().commit_id;
        runtime
            .snapshots()
            .release_snapshot(&result.snapshot)
            .unwrap();
        prior
    };
    let side = BranchId("side".into());
    let (_, fork) = runtime
        .observe_fork_source(&BranchId("main".into()))
        .unwrap();
    runtime.fork_branch(execution, side.clone(), fork).unwrap();
    let carried = ["carried-a", "carried-b"].map(|key| create_on(execution, runtime, &side, key));

    let (_, basis) = runtime.observe_branch(&main).unwrap();
    let assembly = Writer(std::cell::RefCell::new(
        carried
            .into_iter()
            .zip(["output-a", "output-b"])
            .map(|(entity, key)| {
                (
                    output(
                        execution,
                        runtime,
                        &basis,
                        owner,
                        installed,
                        &meaning(entity),
                        key,
                    ),
                    key,
                )
            })
            .collect(),
    ));
    let proof = owner.admit_branch_settlement(worth_proof::BranchSettlementTarget {
        runtime_instance: basis.identity().runtime_instance_id(),
        root: basis.descriptor().root_identity(),
        truth_version: basis.truth_version().as_u64(),
    });
    let admitted_at = worth_foundational::facade::CanonicalTimestamp {
        micros_since_unix_epoch: 0,
    };
    let mut tx = runtime
        .begin_branch_settlement_transaction(&basis, installed, proof, admitted_at)
        .unwrap();
    for entity in carried {
        tx.push_batch(
            create(ClientKey::carried(&RecordRef::Entity(entity))),
            execution.allocation_policy(),
        )
        .unwrap();
    }
    let update = WorkerIntentBatch::new("settlement-edit").push(MutationIntent::Entity(
        EntityMutationIntent::UpdateFields(UpdateEntityFieldsIntent::new(
            edited,
            name_fields("merged"),
        )),
    ));
    tx.push_batch(update, execution.allocation_policy())
        .unwrap();
    let mut sources = [carried[0], carried[1], edited];
    sources.sort_unstable();
    let owners = runtime
        .readmit_settlement_coupled_owners(execution, installed, &basis, (&sources, &[]))
        .unwrap();
    let tx = tx
        .bind_settlement_coupled_producers(installed, owners, coupling(owner))
        .unwrap();
    let proposal = runtime
        .preparation_port()
        .prepare_authored_coupled_transaction(execution, tx, &assembly)
        .unwrap()
        .unwrap()
        .validate(execution, runtime)
        .unwrap();
    let candidate = runtime
        .prepare_validated_proposal(execution, proposal)
        .unwrap();
    let RelationalPublicationOutcome::Performed(performed) = runtime
        .publication_port()
        .compare_and_publish(execution, candidate)
    else {
        panic!("settlement publishes");
    };
    let result = runtime.settle_performed_publication(performed).unwrap();
    assert_eq!(
        result.publication().coupled_settlement_sources(),
        Some(sources.as_slice())
    );
    let coordinate = result.semantic_result().receipt().commit_id;
    runtime
        .snapshots()
        .release_snapshot(&result.snapshot)
        .unwrap();
    (
        coordinate,
        [
            (carried[0], coordinate),
            (carried[1], coordinate),
            (edited, prior),
        ],
    )
}

pub(super) fn meaning(source_scope: EntityId) -> RequiredOutputPublicationMeaning {
    RequiredOutputPublicationMeaning {
        implementation: RequiredOutputProducingImplementation::from_checkpoint(
            [0x11; 16], [0x22; 32],
        )
        .unwrap(),
        family: PRODUCER.into(),
        source_scope,
        source_partition: CanonicalDigestId::new([0; 32]),
        source_epoch: CanonicalDigestId::new([1; 32]),
    }
}

fn coupling(
    owner: &InstalledApplicationPublicationOwner,
) -> worth_proof::AdmittedSettlementCoupling {
    let moves = InstalledReferenceMoveOwner::fresh();
    let admitted = moves.admit_move(ReferenceMoveDecision {
        scope: ReferenceMoveScope {
            home_incarnation: 0,
            ref_incarnation: 1,
            expected_revision: 1,
            move_kind: ReferenceMoveKind::Merge,
            authority_ref: 1,
            auth_epoch: 1,
            protection_epoch: 1,
        },
        draft_digest: [1; 32],
        principal: [2; 32],
        abilities: ReferenceMoveAbilities {
            merge: true,
            ..ReferenceMoveAbilities::default()
        },
    });
    owner
        .admit_settlement_coupling(&moves.authority(), &admitted)
        .unwrap()
}

fn output(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    basis: &AdmittedRelationalBranchBasis,
    owner: &InstalledApplicationPublicationOwner,
    installed: &RelationalInstalledApplicationPublicationAuthority,
    meaning: &RequiredOutputPublicationMeaning,
    key: &str,
) -> RequiredOutputPublication {
    let absence = runtime
        .readmit_required_output_route_absence(execution, installed, basis, meaning)
        .unwrap();
    RequiredOutputPublication::Birth {
        admission: owner.admit_required_output(PRODUCER, [7; 32]),
        absence,
        meaning: meaning.clone(),
        roles: vec![RequiredOutputRoleTarget {
            role: "output".into(),
            entity_name: "settlement-record".into(),
            kind: KindId(1),
            posture: RequiredOutputRolePosture::Create,
            target: EntityReference::Created(CreatedEntityRef {
                partition_id: PartitionId::main(),
                kind_id: KindId(1),
                client_key: ClientKey::raw(key),
            }),
        }],
    }
}

struct Writer(std::cell::RefCell<Vec<(RequiredOutputPublication, &'static str)>>);

impl RelationalAuthoredCoupledProducerAssembly for Writer {
    fn assemble(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
    ) -> Result<ControlFlow<()>, RelationalCoupledAssemblyFailure> {
        for (output, key) in self.0.take() {
            candidate.append_publication(
                execution,
                RelationalCoupledProducerPosture::Publication(output),
                &RelationalContentAttachments::default(),
                vec![create(ClientKey::raw(key))],
            )?;
        }
        Ok(ControlFlow::Continue(()))
    }
}

fn name_fields(value: &str) -> AspectFieldPatch {
    use worth_foundational::facade::{
        AspectFieldLocator, AspectKey, AspectValue, CanonicalFieldPath, FieldKey, LocatorAuthority,
    };
    let name = AspectFieldLocator::new(
        LocatorAuthority::Planned,
        AspectKey::new("name").unwrap(),
        CanonicalFieldPath::single(FieldKey::new("name").unwrap()),
    );
    AspectFieldPatch::from_locator(name, AspectValue::String(value.into()))
}

fn create(key: ClientKey) -> WorkerIntentBatch {
    WorkerIntentBatch::new("settlement-record").push(MutationIntent::Create(CreateIntent::Entity(
        EntitySpec {
            partition_id: PartitionId::main(),
            kind_id: KindId(1),
            client_key: key,
            fields: name_fields("initial"),
        },
    )))
}

fn create_on(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    branch: &BranchId,
    key: &str,
) -> EntityId {
    let (_, basis) = runtime
        .observe_branch(&runtime.branch_identity(branch).unwrap())
        .unwrap();
    let mut tx = runtime
        .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
        .unwrap();
    tx.push_batch(create(ClientKey::raw(key)), execution.allocation_policy())
        .unwrap();
    let result = tx.commit(execution, runtime).unwrap();
    let entity = result.semantic_result().created_entities()[0].assigned;
    runtime
        .snapshots()
        .release_snapshot(&result.snapshot)
        .unwrap();

    entity
}
