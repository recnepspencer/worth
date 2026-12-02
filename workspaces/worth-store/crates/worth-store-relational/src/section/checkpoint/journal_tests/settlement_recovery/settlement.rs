//! A carried source and its output enter the one settlement publication.
use super::*;
use std::cell::Cell;
use std::ops::ControlFlow;
use worth_foundational::facade::CanonicalDigestId;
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
    transactions::{CreatedEntityRef, EntityReference},
};

pub(super) fn publish(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    owner: &InstalledApplicationPublicationOwner,
    installed: &RelationalInstalledApplicationPublicationAuthority,
) -> (CommitId, EntityId) {
    let main = runtime.main_branch_identity();
    create_on(execution, runtime, &BranchId("main".into()), "main-source");
    let side = BranchId("side".into());
    let (_, fork) = runtime
        .observe_fork_source(&BranchId("main".into()))
        .unwrap();
    runtime.fork_branch(execution, side.clone(), fork).unwrap();
    let entity = create_on(execution, runtime, &side, "carried-source");

    let (_, basis) = runtime.observe_branch(&main).unwrap();
    let meaning = meaning(entity);
    let assembly = Writer(Cell::new(Some(output(
        execution, runtime, &basis, owner, installed, &meaning,
    ))));
    let mut tx = runtime
        .begin_branch_transaction(&basis, RelationalTransactionIntent::carrying_identities())
        .unwrap();
    tx.push_batch(
        create(ClientKey::carried(&RecordRef::Entity(entity))),
        execution.allocation_policy(),
    )
    .unwrap();
    let owners = runtime
        .readmit_settlement_coupled_owners(execution, installed, &basis, &[entity])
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
        Some([entity].as_slice())
    );
    let coordinate = result.semantic_result().receipt().commit_id;
    runtime
        .snapshots()
        .release_snapshot(&result.snapshot)
        .unwrap();
    (coordinate, entity)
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
                client_key: ClientKey::raw("producer-output"),
            }),
        }],
    }
}

struct Writer(Cell<Option<RequiredOutputPublication>>);

impl RelationalAuthoredCoupledProducerAssembly for Writer {
    fn assemble(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
    ) -> Result<ControlFlow<()>, RelationalCoupledAssemblyFailure> {
        candidate.append_publication(
            execution,
            RelationalCoupledProducerPosture::Publication(self.0.take().unwrap()),
            &RelationalContentAttachments::default(),
            vec![create(ClientKey::raw("producer-output"))],
        )?;
        Ok(ControlFlow::Continue(()))
    }
}

fn create(key: ClientKey) -> WorkerIntentBatch {
    WorkerIntentBatch::new("settlement-record").push(MutationIntent::Create(CreateIntent::Entity(
        EntitySpec {
            partition_id: PartitionId::main(),
            kind_id: KindId(1),
            client_key: key,
            fields: Default::default(),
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
