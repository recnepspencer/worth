//! The producer writers a settlement's assembly runs, in order.
use super::*;

/// One producer writer the settlement's assembly runs, in order.
pub(super) enum Writer {
    /// Birth of the owned output of `source`, creating `key`.
    Birth {
        source: EntityId,
        key: &'static str,
        dependency: [u8; 32],
    },
    /// Birth plus a validation demand on a record outside this owned output.
    BirthRevalidating {
        source: EntityId,
        key: &'static str,
        target: EntityId,
    },
    /// Preserve `prior`, the output of the settlement's edited source.
    Preserve { dependency: [u8; 32] },
    /// Preserve `unrelated`, whose source the settlement does not name.
    PreserveUnrelated,
    /// A Birth admitted by a publication owner this runtime never installed.
    ForeignBirth { source: EntityId, key: &'static str },
    /// A Birth whose write fails to apply: it updates a record never issued.
    FailingBirth { source: EntityId, key: &'static str },
    /// A Birth that also deletes `member`, which another output owns.
    Trespassing {
        source: EntityId,
        key: &'static str,
        member: EntityId,
    },
}

pub(super) struct Producers<'a> {
    pub(super) settled: &'a Settled,
    pub(super) writers: Vec<Writer>,
}

impl RelationalAuthoredCoupledProducerAssembly for Producers<'_> {
    fn assemble(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
    ) -> Result<ControlFlow<()>, RelationalCoupledAssemblyFailure> {
        let settled = self.settled;
        let world = &settled.world;
        for writer in &self.writers {
            let (posture, batch) = match writer {
                Writer::Birth {
                    source,
                    key,
                    dependency,
                } => (
                    birth(settled, execution, &world.owner, *source, key, *dependency),
                    create(key),
                ),
                Writer::BirthRevalidating {
                    source,
                    key,
                    target,
                } => (
                    birth(settled, execution, &world.owner, *source, key, [7; 32]),
                    create(key).push(MutationIntent::Entity(EntityMutationIntent::Revalidate(
                        worth_relational::facade::transactions::RevalidateEntityIntent {
                            entity_id: *target,
                        },
                    ))),
                ),
                Writer::ForeignBirth { source, key } => {
                    let foreign = worth_proof::InstalledApplicationPublicationOwner::fresh();
                    (
                        birth(settled, execution, &foreign, *source, key, [0xf0; 32]),
                        create(key),
                    )
                }
                Writer::FailingBirth { source, key } => {
                    let never = EntityId::new(PartitionId::main(), 1 << 20, 1);
                    (
                        birth(settled, execution, &world.owner, *source, key, [0xf1; 32]),
                        create(key).push(update(never, "never-issued").intents[0].clone()),
                    )
                }
                Writer::Trespassing {
                    source,
                    key,
                    member,
                } => (
                    birth(settled, execution, &world.owner, *source, key, [0xf3; 32]),
                    create(key).push(MutationIntent::Entity(EntityMutationIntent::Delete(
                        DeleteEntityIntent { entity_id: *member },
                    ))),
                ),
                Writer::Preserve { dependency } => preserve(world, &settled.prior, *dependency),
                Writer::PreserveUnrelated => preserve(world, &settled.unrelated, [0xf2; 32]),
            };
            candidate.append_publication(
                execution,
                posture,
                &RelationalContentAttachments::default(),
                vec![batch],
            )?;
        }
        Ok(ControlFlow::Continue(()))
    }
}

pub(super) fn birth(
    settled: &Settled,
    execution: &ExecutionRequest<'_, '_>,
    owner: &worth_proof::InstalledApplicationPublicationOwner,
    source: EntityId,
    key: &str,
    dependency: [u8; 32],
) -> RelationalCoupledProducerPosture {
    let meaning = settled.meaning(source);
    let absence = settled
        .world
        .runtime
        .readmit_required_output_route_absence(
            execution,
            &settled.world.installed,
            &settled.world.basis(),
            &meaning,
        )
        .unwrap();
    RelationalCoupledProducerPosture::Publication(RequiredOutputPublication::Birth {
        admission: owner.admit_required_output(OWNED, dependency),
        absence,
        meaning,
        roles: vec![created(key)],
    })
}

pub(super) fn preserve(
    world: &World,
    prior: &RelationalRequiredOutputPublication,
    dependency: [u8; 32],
) -> (RelationalCoupledProducerPosture, WorkerIntentBatch) {
    let running = world.owner.admit_required_output(OWNED, dependency);
    let admission = world
        .owner
        .admit_required_output_succession(running, prior.authority())
        .unwrap();
    let output = prior.members().next().unwrap().3;
    let posture =
        RelationalCoupledProducerPosture::Publication(RequiredOutputPublication::Preserve {
            admission,
            predecessor: prior.clone(),
            meaning: prior.meaning().clone(),
            roles: prior
                .members()
                .map(|(role, entity, _, id)| RequiredOutputRoleTarget {
                    role: role.into(),
                    entity_name: entity.into(),
                    kind: KindId(1),
                    posture: RequiredOutputRolePosture::Preserve,
                    target: EntityReference::Existing(id),
                })
                .collect(),
        });
    (posture, update(output, "preserved-at-settlement"))
}
