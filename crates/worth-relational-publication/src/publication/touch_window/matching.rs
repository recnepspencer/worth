//! Interpret Relational's canonical touch graph for a caller's borrowed interest.
use super::{CommitTouchEntities, CommitTouchInterest, Denial, RelationMembership};
use contracts::identity::data::EntityId;
use contracts::transactions::data::primitives::RecordRef;
use worth_execution::{ExecutionOrderedMap, ExecutionRequest, MapKernelContext};
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::descriptive_touches::RelationalDescriptiveTouch as Touch;
use worth_relational_contracts::internal_port as contracts;

pub(super) enum CommitMatch {
    Irrelevant,
    Possible,
    Exact(ExecutionOrderedMap<EntityId, ()>),
}

pub(super) fn select_touches(
    execution: ExecutionRequest<'_, '_>,
    context: &mut MapKernelContext<'_, '_>,
    interest: CommitTouchInterest<'_>,
    touches: Option<&[Touch]>,
    page_full: bool,
) -> Result<CommitMatch, Denial> {
    let Some(touches) = touches else {
        return Ok(CommitMatch::Possible);
    };
    let mut entities = ExecutionOrderedMap::default();
    let (watched, every_commit) = match interest {
        CommitTouchInterest::RelationMembership(expected) => {
            for touch in touches {
                context
                    .checkpoint(1)
                    .map_err(worth_execution::WorkCeilingDenial::Stopped)?;
                if let Touch::RelationMembership {
                    kind,
                    source,
                    target,
                    ..
                } = touch
                    && expected == RelationMembership(*kind, *source, *target)
                {
                    return Ok(CommitMatch::Exact(entities));
                }
            }
            return Ok(CommitMatch::Irrelevant);
        }
        CommitTouchInterest::EveryCommit(watched) => (watched, true),
        CommitTouchInterest::Entities(watched) => (watched, false),
    };
    if page_full && every_commit {
        return Ok(CommitMatch::Exact(entities));
    }
    if watched.is_empty() {
        return Ok(if every_commit {
            CommitMatch::Exact(entities)
        } else {
            CommitMatch::Irrelevant
        });
    }
    for touch in touches {
        context
            .checkpoint(1)
            .map_err(worth_execution::WorkCeilingDenial::Stopped)?;
        for entity in endpoints(touch).into_iter().flatten() {
            if watched.contains(context, &entity)? {
                if page_full {
                    return Ok(CommitMatch::Exact(entities));
                }
                context
                    .checkpoint(u64::from(entities.len().checked_ilog2().unwrap_or(0)) * 2 + 1)
                    .map_err(worth_execution::WorkCeilingDenial::Stopped)?;
                if entities.get(&entity).is_none() {
                    entities
                        .insert_cloned_native_for_request(&entity, &(), execution)
                        .map_err(ordered_storage_denial)?;
                }
            }
        }
    }
    Ok(if every_commit || !entities.is_empty() {
        CommitMatch::Exact(entities)
    } else {
        CommitMatch::Irrelevant
    })
}

impl CommitTouchEntities<'_> {
    fn is_empty(&self) -> bool {
        match self {
            Self::Set(set) => set.is_empty(),
            Self::Slice(slice) => slice.is_empty(),
        }
    }

    fn contains(
        &self,
        context: &mut MapKernelContext<'_, '_>,
        entity: &EntityId,
    ) -> Result<bool, Denial> {
        let work = match self {
            Self::Set(set) => u64::from(set.len().checked_ilog2().unwrap_or(0)) + 1,
            Self::Slice(slice) => slice.len() as u64,
        };
        context
            .checkpoint(work)
            .map_err(worth_execution::WorkCeilingDenial::Stopped)?;
        Ok(match self {
            Self::Set(set) => set.contains(entity),
            Self::Slice(slice) => slice.contains(entity),
        })
    }
}

fn endpoints(touch: &Touch) -> [Option<EntityId>; 2] {
    match touch {
        Touch::EntityLifecycle { entity, .. }
        | Touch::AspectRevision {
            record: RecordRef::Entity(entity),
            ..
        }
        | Touch::FieldRevision {
            record: RecordRef::Entity(entity),
            ..
        }
        | Touch::AdjacencyRevision { anchor: entity, .. } => [Some(*entity), None],
        Touch::RelationMembership { source, target, .. } => [Some(*source), Some(*target)],
        _ => [None, None],
    }
}

fn ordered_storage_denial(denial: worth_execution::ExecutionOrderedMapDenial) -> Denial {
    use worth_execution::{
        ExecutionAllocationDenialClass as Class, ExecutionOrderedMapDenial as Map,
    };
    match denial {
        Map::Request(cause) => cause.into(),
        Map::CapacityOverflow => Denial::ChargedBytesOverflow,
        Map::Allocation(cause) => match cause.classify() {
            Class::Request(denial) => denial.into(),
            _ => Denial::AllocationFailed,
        },
    }
}
