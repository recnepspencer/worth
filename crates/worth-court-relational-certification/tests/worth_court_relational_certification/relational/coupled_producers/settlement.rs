//! A settlement commit couples producer outputs only under its admitted move.
use super::super::durable_publication::branch_history_publications::{
    create_entity_outcome_on_branch, fork,
};
use super::*;
use worth_foundational::facade::CanonicalTimestamp;
use worth_proof::{
    AdmittedSettlementCoupling, BranchSettlementTarget, InstalledReferenceMoveOwner,
    ReferenceMoveAbilities, ReferenceMoveDecision, ReferenceMoveKind, ReferenceMoveScope,
};
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::publication::AuthoredRetirementRefusal as Cause;
mod atomic;
mod atomicity;
mod authority;
mod producers;
mod recovery;
use producers::{Producers, Writer};

const OWNED: &str = "owned";
const SETTLEMENT_TIME: CanonicalTimestamp = CanonicalTimestamp {
    micros_since_unix_epoch: 0,
};

fn settlement_target(basis: &AdmittedRelationalBranchBasis) -> BranchSettlementTarget {
    BranchSettlementTarget {
        runtime_instance: basis.identity().runtime_instance_id(),
        root: basis.descriptor().root_identity(),
        truth_version: basis.truth_version().as_u64(),
    }
}

/// Main holds an owned output on `source` and an unrelated one on `carrier`;
/// a side branch issued the two identities a merge carries into main.
struct Settled {
    world: World,
    carried: [EntityId; 2],
    prior: RelationalRequiredOutputPublication,
    unrelated: RelationalRequiredOutputPublication,
    moves: InstalledReferenceMoveOwner,
}

impl Settled {
    fn new(execution: &ExecutionRequest<'_, '_>) -> Self {
        Self::from_world(execution, World::new(execution, true, true))
    }

    fn from_world(execution: &ExecutionRequest<'_, '_>, world: World) -> Self {
        let prior = world.birth(execution, OWNED, "owned-output");
        let unrelated = birth_on(&world, execution, world.carrier, "carrier-output");
        fork(execution, &world.runtime, "side");
        let carried = ["carried-a", "carried-b"].map(|key| {
            let outcome = create_entity_outcome_on_branch(
                execution,
                &world.runtime,
                key,
                BranchId("side".into()),
            );
            let id = changed_entities(&outcome)[0];
            release_test_commit_snapshot(&world.runtime, &outcome);
            id
        });
        Self {
            world,
            carried,
            prior,
            unrelated,
            moves: InstalledReferenceMoveOwner::fresh(),
        }
    }

    /// Every source the merge writes: both carried records and `source`.
    fn sources(&self) -> Vec<EntityId> {
        vec![self.carried[0], self.carried[1], self.world.source]
    }

    fn coupling(&self) -> AdmittedSettlementCoupling {
        let admitted = self.moves.admit_move(merge_move());
        self.world
            .owner
            .admit_settlement_coupling(&self.moves.authority(), &admitted)
            .expect("an admitted merge couples")
    }

    /// The merge's records: both side records under the identities the side
    /// was issued, and the side's edit of `source`.
    fn merge_batch(&self) -> WorkerIntentBatch {
        let mut batch = update(self.world.source, "merged-source");
        for (index, id) in self.carried.iter().enumerate() {
            batch = batch.push(MutationIntent::Create(CreateIntent::Entity(EntitySpec {
                partition_id: id.partition_id,
                kind_id: KindId(1),
                client_key: ClientKey::carried(&RecordRef::Entity(*id)),
                fields: string_aspect_field_patch([(
                    aspect_key("name"),
                    field_key("name"),
                    ["carried-a", "carried-b"][index],
                )]),
            })));
        }
        batch
    }

    fn merging(&self, execution: &ExecutionRequest<'_, '_>) -> BranchBoundRelationalTransaction {
        let basis = self.world.basis();
        let proof = self
            .world
            .owner
            .admit_branch_settlement(settlement_target(&basis));
        let mut tx = self
            .world
            .runtime
            .begin_branch_settlement_transaction(
                &basis,
                &self.world.installed,
                proof,
                SETTLEMENT_TIME,
            )
            .unwrap();
        tx.push_batch(self.merge_batch(), execution.allocation_policy())
            .unwrap();
        tx
    }

    fn owners(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        sources: &[EntityId],
    ) -> RelationalAuthoredCoupledOwners {
        self.world
            .runtime
            .readmit_settlement_coupled_owners(
                execution,
                &self.world.installed,
                &self.world.basis(),
                (sources, &[]),
            )
            .unwrap()
    }

    /// Bind, assemble and validate the merge with `writers`.
    fn settle(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        writers: Vec<Writer>,
    ) -> Result<ValidatedRelationalProposal, TransactionCommitError> {
        self.settle_named(execution, &self.sources(), writers)
    }

    /// As `settle`, with the coupling naming only `sources`.
    fn settle_named(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        sources: &[EntityId],
        writers: Vec<Writer>,
    ) -> Result<ValidatedRelationalProposal, TransactionCommitError> {
        let owners = self.owners(execution, sources);
        let bound = self.merging(execution).bind_settlement_coupled_producers(
            &self.world.installed,
            owners,
            self.coupling(),
        )?;
        let assembly = Producers {
            settled: self,
            writers,
        };
        self.world
            .runtime
            .preparation_port()
            .prepare_authored_coupled_transaction(execution, bound, &assembly)?
            .expect("completed real assembly")
            .validate(execution, &self.world.runtime)
    }

    fn meaning(&self, source: EntityId) -> RequiredOutputPublicationMeaning {
        meaning_on(&self.world, source)
    }

    /// Whether `source`'s owned route has no output at main's head.
    fn absent(&self, execution: &ExecutionRequest<'_, '_>, source: EntityId) -> bool {
        self.world
            .runtime
            .readmit_required_output_route_absence(
                execution,
                &self.world.installed,
                &self.world.basis(),
                &self.meaning(source),
            )
            .unwrap()
            .is_some()
    }

    /// The output currently published on `source`'s owned route.
    fn current(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        source: EntityId,
    ) -> Option<RelationalRequiredOutputPublication> {
        self.world
            .runtime
            .readmit_current_owned_output_successor(
                execution,
                &self.world.installed,
                &self.world.basis(),
                OWNED,
                &self.meaning(source),
            )
            .unwrap()
    }
}

fn meaning_on(world: &World, source: EntityId) -> RequiredOutputPublicationMeaning {
    let mut meaning = world.meaning(OWNED);
    meaning.source_scope = source;
    meaning
}

/// Publish an owned output of `source` in an ordinary commit of main.
fn birth_on(
    world: &World,
    execution: &ExecutionRequest<'_, '_>,
    source: EntityId,
    key: &str,
) -> RelationalRequiredOutputPublication {
    let meaning = meaning_on(world, source);
    let absence = world
        .runtime
        .readmit_required_output_route_absence(
            execution,
            &world.installed,
            &world.basis(),
            &meaning,
        )
        .unwrap();
    let mut tx = begin_main_transaction(&world.runtime);
    tx.push_batch(create(key), execution.allocation_policy())
        .unwrap();
    let proposal = tx
        .validate(execution, &world.runtime)
        .unwrap()
        .bind_required_output_publication(
            &world.installed,
            RequiredOutputPublication::Birth {
                admission: world.owner.admit_required_output(OWNED, [1; 32]),
                absence,
                meaning,
                roles: vec![created(key)],
            },
        )
        .unwrap();
    let result = world.publish(execution, proposal);
    let publication = result
        .required_output_publication(&world.installed)
        .unwrap();
    release_test_commit_snapshot(&world.runtime, &result);
    publication
}

fn merge_move() -> ReferenceMoveDecision {
    move_of(ReferenceMoveKind::Merge)
}

fn move_of(move_kind: ReferenceMoveKind) -> ReferenceMoveDecision {
    ReferenceMoveDecision {
        scope: ReferenceMoveScope {
            home_incarnation: 0,
            ref_incarnation: 1,
            expected_revision: 3,
            move_kind,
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

fn require_refusal(error: TransactionCommitError, cause: Cause) {
    let TransactionCommitError::Publication { error, .. } = error else {
        panic!("typed Native refusal: {error:?}")
    };
    assert_eq!(
        error.authored_retirement_refusal(),
        Some(cause),
        "{}",
        error.detail
    );
}
