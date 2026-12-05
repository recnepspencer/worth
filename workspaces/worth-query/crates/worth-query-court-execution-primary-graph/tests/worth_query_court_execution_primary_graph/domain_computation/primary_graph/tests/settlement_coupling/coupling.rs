//! A settlement couples the producers of the sources its candidate writes,
//! against real Native installation, branches and coupled assembly.
use worth_query_execution_query::facade::domain_computation::primary_graph::provider::invariant_execution::settlement_coupling::binding::bind_settlement_coupling;
use worth_query_execution_query::facade::domain_computation::primary_graph::provider::invariant_execution::settlement_coupled_sources;
use std::ops::ControlFlow;
use worth_execution::ExecutionRequest;
use worth_proof::{
    InstalledApplicationPublicationOwner, InstalledReferenceMoveOwner, ReferenceMoveAbilities,
    ReferenceMoveDecision, ReferenceMoveKind, ReferenceMoveScope,
};
use worth_relational::facade::config::CascadeDeletePolicy;
use worth_relational::facade::content::RelationalContentAttachments;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::{EntityId, KindId, PartitionId};
use worth_relational::facade::mvcc::*;
use worth_relational::facade::publication::AuthoredRetirementRefusal;
use worth_relational::facade::runtime::{RelationalRuntime, RelationalRuntimeApi};
use worth_relational::facade::schema::{
    register_current_publication_storage, RelationalSchemaRegistry,
};
use worth_relational::facade::symbols::ClientKey;
use worth_relational::facade::transactions::*;
use worth_testkit_relational::aspect_storage::publications::{
    begin_main_transaction, changed_entities, release_test_commit_snapshot,
    string_aspect_field_patch,
};
use worth_testkit_relational::aspect_storage::{aspect_key, field_key, AspectSchemaFixture};
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

const OWNED: &str = "owned";

/// Main holds `source` and `carrier`; a side branch issued two identities the
/// merge carries in. The merge writes `source` and both carried records.
struct Settled {
    runtime: RelationalRuntime,
    owner: InstalledApplicationPublicationOwner,
    installed: RelationalInstalledApplicationPublicationAuthority,
    source: EntityId,
    carrier: EntityId,
    carried: [EntityId; 2],
    moves: InstalledReferenceMoveOwner,
}

/// One producer the settlement's assembly runs: a Birth of `source`'s owned
/// output creating `key`, whose write fails to apply when `fails`.
struct Producer {
    source: EntityId,
    key: &'static str,
    fails: bool,
}

struct Producers<'a> {
    settled: &'a Settled,
    producers: Vec<Producer>,
}

impl RelationalAuthoredCoupledProducerAssembly for Producers<'_> {
    fn assemble(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
    ) -> Result<ControlFlow<()>, RelationalCoupledAssemblyFailure> {
        let settled = self.settled;
        for (at, producer) in self.producers.iter().enumerate() {
            let meaning = settled.meaning(producer.source);
            let absence = settled
                .runtime
                .readmit_required_output_route_absence(
                    execution,
                    &settled.installed,
                    &settled.basis(),
                    &meaning,
                )
                .unwrap();
            let mut batch = WorkerIntentBatch::new(producer.key).push(create(producer.key));
            if producer.fails {
                let never = EntityId::new(PartitionId::main(), 1 << 20, 1);
                batch = batch.push(update(never, "never-issued"));
            }
            candidate.append_publication(
                execution,
                RelationalCoupledProducerPosture::Publication(RequiredOutputPublication::Birth {
                    admission: settled
                        .owner
                        .admit_required_output(OWNED, [at as u8 + 1; 32]),
                    absence,
                    meaning,
                    roles: vec![created(producer.key)],
                }),
                &RelationalContentAttachments::default(),
                vec![batch],
            )?;
        }
        Ok(ControlFlow::Continue(()))
    }
}

impl Settled {
    fn new(execution: &ExecutionRequest<'_, '_>) -> Self {
        let fixture = AspectSchemaFixture::with_default_declared_aspects(
            CascadeDeletePolicy::RetainDanglingForAudit,
        );
        let registry = register_current_publication_storage(
            fixture.build_registry(),
            &fixture.schema_id,
            fixture.schema_version_id,
        )
        .unwrap();
        let mut runtime = RelationalRuntimeApi::builder()
            .schema_registry(registry)
            .build()
            .unwrap();
        let (owner, installed) = runtime
            .prepare_initial_schema_installation()
            .unwrap()
            .install(RelationalSchemaRegistry::new())
            .unwrap()
            .issue_application_publication_owner();
        let installed = installed.with_source_scope_owned_producers([(OWNED.into(), KindId(1))]);
        let [source, carrier] = commit_on(execution, &runtime, "main", ["source", "carrier"]);
        let (_, fork_basis) = runtime
            .observe_fork_source(&BranchId("main".into()))
            .unwrap();
        runtime
            .fork_branch(execution, BranchId("side".into()), fork_basis)
            .unwrap();
        let carried = commit_on(execution, &runtime, "side", ["carried-a", "carried-b"]);
        Self {
            runtime,
            owner,
            installed,
            source,
            carrier,
            carried,
            moves: InstalledReferenceMoveOwner::fresh(),
        }
    }

    fn basis(&self) -> worth_relational::facade::branch::AdmittedRelationalBranchBasis {
        let main = self.runtime.main_branch_identity();
        self.runtime.observe_branch(&main).unwrap().1
    }

    fn meaning(&self, source: EntityId) -> RequiredOutputPublicationMeaning {
        RequiredOutputPublicationMeaning {
            implementation: RequiredOutputProducingImplementation::from_checkpoint(
                [0x11; 16], [0x22; 32],
            )
            .unwrap(),
            family: OWNED.into(),
            source_scope: source,
            source_partition: worth_foundational_identities::facade::CanonicalDigestId::new(
                [0; 32],
            ),
            source_epoch: worth_foundational_identities::facade::CanonicalDigestId::new([1; 32]),
        }
    }

    /// The merge body: an edit of `source` and both carried records.
    fn merging(&self, execution: &ExecutionRequest<'_, '_>) -> BranchBoundRelationalTransaction {
        let mut batch = WorkerIntentBatch::new("merge").push(update(self.source, "merged"));
        for (id, name) in self.carried.iter().zip(["carried-a", "carried-b"]) {
            batch = batch.push(MutationIntent::Create(CreateIntent::Entity(EntitySpec {
                partition_id: id.partition_id,
                kind_id: KindId(1),
                client_key: ClientKey::carried(&RecordRef::Entity(*id)),
                fields: string_aspect_field_patch([(aspect_key("name"), field_key("name"), name)]),
            })));
        }
        let basis = self.basis();
        let proof = self
            .owner
            .admit_branch_settlement(worth_proof::BranchSettlementTarget {
                runtime_instance: basis.identity().runtime_instance_id(),
                root: basis.descriptor().root_identity(),
                truth_version: basis.truth_version().as_u64(),
            });
        let admitted_at = worth_foundational::facade::CanonicalTimestamp {
            micros_since_unix_epoch: 0,
        };
        let mut transaction = self
            .runtime
            .begin_branch_settlement_transaction(&basis, &self.installed, proof, admitted_at)
            .unwrap();
        transaction
            .push_batch(batch, execution.allocation_policy())
            .unwrap();
        transaction
    }

    /// Bind the merge under a fresh admitted Merge move, run `producers` on
    /// its unpublished candidate, and validate the whole commit.
    fn settle(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        producers: Vec<Producer>,
    ) -> Result<ValidatedRelationalProposal, TransactionCommitError> {
        let admitted = self.moves.admit_move(merge_move());
        let coupling = self
            .owner
            .admit_settlement_coupling(&self.moves.authority(), &admitted)
            .expect("an admitted merge couples");
        let merging = self.merging(execution);
        let sources = settlement_coupled_sources(execution, &self.runtime, &merging).unwrap();
        let bound = bind_settlement_coupling(
            &self.runtime,
            execution,
            &self.installed,
            merging,
            (&sources, &[]),
            coupling,
        )?;
        let assembly = Producers {
            settled: self,
            producers,
        };
        self.runtime
            .preparation_port()
            .prepare_authored_coupled_transaction(execution, bound, &assembly)?
            .expect("the assembly completed")
            .validate(execution, &self.runtime)
    }
}

#[test]
fn a_settlement_assembles_the_producers_of_every_source_it_writes() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let settled = Settled::new(execution);
    let producers = [settled.carried[0], settled.carried[1], settled.source]
        .into_iter()
        .zip(["output-a", "output-b", "output-source"])
        .map(|(source, key)| birth(source, key))
        .collect();
    let proposal = settled
        .settle(execution, producers)
        .expect("every written source's producer couples");
    assert_eq!(proposal.coupled_participants().count(), 3);
}

#[test]
fn a_failing_producer_refuses_the_settlement_and_leaves_nothing() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let settled = Settled::new(execution);
    let before = settled.basis();
    let failing = Producer {
        fails: true,
        ..birth(settled.carried[1], "output-b")
    };
    let producers = vec![birth(settled.carried[0], "output-a"), failing];
    assert!(settled.settle(execution, producers).is_err());
    // Nothing published, and no custody blocks the next settlement.
    assert_eq!(settled.basis().descriptor(), before.descriptor());
    let producers = vec![birth(settled.carried[0], "output-a")];
    assert!(settled.settle(execution, producers).is_ok());
}

#[test]
fn a_producer_of_a_source_outside_the_diff_is_refused() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let settled = Settled::new(execution);
    // `carrier` is held by main but untouched by the merge: never selected.
    let error = settled
        .settle(execution, vec![birth(settled.carrier, "output-carrier")])
        .expect_err("only the diff's sources couple");
    let TransactionCommitError::Publication { error, .. } = error else {
        panic!("typed Native refusal: {error:?}")
    };
    assert_eq!(
        error.authored_retirement_refusal(),
        Some(AuthoredRetirementRefusal::ExtraCoupledOwner),
        "{}",
        error.detail
    );
}

fn birth(source: EntityId, key: &'static str) -> Producer {
    Producer {
        source,
        key,
        fails: false,
    }
}

/// Commit one record per key to `branch`, returning their identities.
fn commit_on<const N: usize>(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    branch: &str,
    keys: [&str; N],
) -> [EntityId; N] {
    let identity = runtime.branch_identity(&BranchId(branch.into())).unwrap();
    let (_, basis) = runtime.observe_branch(&identity).unwrap();
    let mut transaction = if branch == "main" {
        begin_main_transaction(runtime)
    } else {
        runtime
            .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
            .unwrap()
    };
    let batch = keys
        .iter()
        .fold(WorkerIntentBatch::new(branch), |batch, key| {
            batch.push(create(key))
        });
    transaction
        .push_batch(batch, execution.allocation_policy())
        .unwrap();
    let outcome = transaction.commit(execution, runtime).unwrap();
    let created = changed_entities(&outcome).try_into().unwrap();
    release_test_commit_snapshot(runtime, &outcome);
    created
}

fn create(key: &str) -> MutationIntent {
    MutationIntent::Create(CreateIntent::Entity(EntitySpec {
        partition_id: PartitionId::main(),
        kind_id: KindId(1),
        client_key: ClientKey::raw(key),
        fields: string_aspect_field_patch([(aspect_key("name"), field_key("name"), key)]),
    }))
}

fn update(id: EntityId, value: &str) -> MutationIntent {
    MutationIntent::Entity(EntityMutationIntent::UpdateFields(
        UpdateEntityFieldsIntent {
            entity_id: id,
            fields: string_aspect_field_patch([(aspect_key("name"), field_key("name"), value)])
                .into(),
        },
    ))
}

fn created(key: &str) -> RequiredOutputRoleTarget {
    RequiredOutputRoleTarget {
        role: key.into(),
        entity_name: "node".into(),
        kind: KindId(1),
        posture: RequiredOutputRolePosture::Create,
        target: EntityReference::Created(CreatedEntityRef {
            partition_id: PartitionId::main(),
            kind_id: KindId(1),
            client_key: ClientKey::raw(key),
        }),
    }
}

pub(super) fn merge_move() -> ReferenceMoveDecision {
    ReferenceMoveDecision {
        scope: ReferenceMoveScope {
            home_incarnation: 0,
            ref_incarnation: 1,
            expected_revision: 3,
            move_kind: ReferenceMoveKind::Merge,
            authority_ref: 1,
            auth_epoch: 1,
            protection_epoch: 1,
        },
        draft_digest: [3; 32],
        principal: [4; 32],
        abilities: ReferenceMoveAbilities {
            merge: true,
            ..ReferenceMoveAbilities::default()
        },
    }
}
