//! Semantic mutation touches projected from one owner-validated plan.
use crate::contracts::identity::data::primitives::KindId;
use crate::contracts::identity::data::record_ids::{EntityId, RelationId};
use crate::contracts::transactions::data::outcomes::commit_conflict::CommitConflictOwnerPort as _;
use crate::contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitErrorOwnerPort as _;
use std::sync::Arc;
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_foundational::facade::{AspectContract, AspectFieldLocator, FieldKey};
#[path = "touches/aspect_patch.rs"]
pub mod aspect_patch;

#[path = "touches/collection.rs"]
pub mod collection;
#[path = "touches/intent_projection.rs"]
pub mod intent_projection;
#[path = "touches/inverse_projection.rs"]
pub mod inverse_projection;
#[path = "touches/preparation.rs"]
pub mod preparation;

#[path = "touches/work_observation.rs"]
pub mod work_observation;

/// One semantic locus touched by an invariant-validated Relational mutation.
///
/// The two `Unrepresentable` variants preserve owner truth for mutation forms
/// that cannot honestly be admitted as an exact field or graph-edge touch.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ValidatedMutationTouch {
    CreateEntity {
        kind: KindId,
    },
    DeleteEntity {
        kind: KindId,
    },
    WriteEntityField {
        kind: KindId,
        locator: AspectFieldLocator,
    },
    LinkRelation {
        kind: KindId,
    },
    /// A supplied field on a newly created relation; never an update grant.
    InitializeRelationField {
        kind: KindId,
        locator: AspectFieldLocator,
    },
    WriteRelationField {
        kind: KindId,
        locator: AspectFieldLocator,
    },
    UnlinkRelation {
        kind: KindId,
    },
    UnrepresentableEntityMutation {
        kind: KindId,
    },
    /// One unchanged record brought back under judgement. It is not a write:
    /// the record's stored state is exactly what it was before the candidate.
    RevalidateEntity {
        kind: KindId,
    },
    /// One unchanged relation brought back under judgment, without an edge write.
    RevalidateRelation {
        kind: KindId,
    },
    UnrepresentableRelationMutation {
        kind: KindId,
    },
    /// A supplied field on a newly created entity.
    InitializeEntityField {
        kind: KindId,
        locator: AspectFieldLocator,
    },
}

impl ValidatedMutationTouch {
    pub const fn kind(&self) -> KindId {
        match self {
            Self::CreateEntity { kind }
            | Self::DeleteEntity { kind }
            | Self::WriteEntityField { kind, .. }
            | Self::InitializeEntityField { kind, .. }
            | Self::LinkRelation { kind }
            | Self::InitializeRelationField { kind, .. }
            | Self::WriteRelationField { kind, .. }
            | Self::UnlinkRelation { kind }
            | Self::UnrepresentableEntityMutation { kind }
            | Self::RevalidateEntity { kind }
            | Self::RevalidateRelation { kind }
            | Self::UnrepresentableRelationMutation { kind } => *kind,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ValidatedMutationTouchProjectionWork {
    validated_intents_examined: usize,
    mutation_targets_materialized: usize,
    owner_state_lookups: usize,
}

impl ValidatedMutationTouchProjectionWork {
    pub const fn validated_intents_examined(self) -> usize {
        self.validated_intents_examined
    }

    pub const fn mutation_targets_materialized(self) -> usize {
        self.mutation_targets_materialized
    }

    pub const fn owner_state_lookups(self) -> usize {
        self.owner_state_lookups
    }
}

/// A whole-struct effect on one actual prior or supplied field. Borrowing the
/// candidate's admitted contract preserves its full meaning without copying it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ValidatedEntityStructTouch<'proposal> {
    kind: KindId,
    contract: &'proposal AspectContract,
    entity: EntityId,
    field: Option<&'proposal FieldKey>,
    before_present: bool,
    after_present: bool,
}
impl ValidatedEntityStructTouch<'_> {
    pub const fn kind(&self) -> KindId {
        self.kind
    }
    pub const fn contract(&self) -> &AspectContract {
        self.contract
    }
    pub fn field(&self) -> &FieldKey {
        self.field
            .expect(/* Proof: Struct-field groups are constructed only with Some(field); presence-only groups take the separate presence effect path. */ "presence-only groups are unrepresentable, never struct field effects")
    }
    pub const fn before_present(&self) -> bool {
        self.before_present
    }
    pub const fn after_present(&self) -> bool {
        self.after_present
    }
}

#[derive(Debug)]
struct TouchBacking<'proposal> {
    touches: Vec<ValidatedMutationTouch>,
    structs: Vec<ValidatedEntityStructTouch<'proposal>>,
    // Last to drop: all returned allocation and nested locator charges survive
    // every shared observer and are released only after their owned payload.
    _memory: Option<ExecutionMemoryReservation>,
}
#[derive(Clone, Debug)]
pub struct ValidatedMutationTouches<'proposal> {
    backing: Arc<TouchBacking<'proposal>>,
    work: ValidatedMutationTouchProjectionWork,
}
impl ValidatedMutationTouches<'_> {
    pub fn touches(&self) -> &[ValidatedMutationTouch] {
        &self.backing.touches
    }
    pub fn struct_touches(&self) -> &[ValidatedEntityStructTouch<'_>] {
        &self.backing.structs
    }
    pub const fn work(&self) -> ValidatedMutationTouchProjectionWork {
        self.work
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ValidatedMutationTouchProjectionError {
    AuthoredRestoration(crate::contracts::publication::data::publication_error::PublicationError),
    MissingEntityKind(EntityId),
    MissingRelationKind(RelationId),
    Execution(crate::contracts::transactions::data::outcomes::transaction_commit_error::CommitExecutionDenial),
    Allocation(worth_execution::ExecutionAllocationDenial),
}
/// Project semantic touches directly from an applied suffix's normalized intents
/// and current working state, charged to `execution` (PR C append-time touches).
pub fn project_applied_intents(
    execution: &ExecutionRequest<'_, '_>,
    state: &worth_relational_storage::internal_port::storage::overlay::working_state::WorkingState,
    intents: &[crate::contracts::transactions::data::intents::mutation_intent::MutationIntent],
) -> Result<
    Vec<ValidatedMutationTouch>,
    crate::contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError,
>{
    use crate::contracts::execution::request_stage::checkpoint;
    use crate::contracts::transactions::data::intents::mutation_intent::EntityMutationIntent;
    use crate::contracts::transactions::data::intents::mutation_intent::MutationIntent;

    let map_err = |err: ValidatedMutationTouchProjectionError| {
        match err {
        ValidatedMutationTouchProjectionError::Execution(cause) => {
            crate::contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError::execution(cause)
        }
        ValidatedMutationTouchProjectionError::Allocation(denial) => {
            crate::contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError::conflict(
                crate::contracts::transactions::data::outcomes::commit_conflict::CommitConflict::new(
                    crate::contracts::transactions::data::outcomes::conflict_class::ConflictClass::ExecutionAllocationDenied { denial },
                ),
            )
        }
        other => crate::contracts::transactions::data::outcomes::transaction_commit_error::origin_denial(format!("applied touch projection failed: {other:?}")),
    }
    };
    let mut touches = Vec::new();
    execution
        .run_native_with_checkpoint(|context| {
            let mut charge = |units: u64| {
                checkpoint(context, units).map_err(|stop| collection::execution(stop.into()))
            };
            let mut sink = collection::TouchCollection {
                extent: collection::Extent::default(),
                backing: Some(TouchBacking {
                    touches: Vec::new(),
                    structs: Vec::new(),
                    _memory: None,
                }),
                failure: None,
                checkpoint: &mut charge,
            };
            let mut work = ValidatedMutationTouchProjectionWork::default();
            for intent in intents {
                (sink.checkpoint)(1).map_err(map_err)?;
                match intent {
                    MutationIntent::Entity(EntityMutationIntent::ApplyAspectPatch(spec)) => {
                        let kind = intent_projection::entity_kind(state, spec.entity_id, &mut work)
                            .map_err(map_err)?;
                        intent_projection::project_entity_aspect_patch(
                            kind,
                            &spec.aspect_patch,
                            &mut sink,
                            false,
                        );
                    }
                    _ => intent_projection::project_intent(intent, state, &mut sink, &mut work)
                        .map_err(map_err)?,
                }
                if let Some(failure) = sink.failure.take() {
                    return Err(map_err(failure));
                }
            }
            let backing = sink.backing.expect("owned touch backing");
            touches = backing.touches;
            let comparisons = touches.len().saturating_mul(
                usize::BITS as usize - touches.len().max(1).leading_zeros() as usize,
            );
            checkpoint(context, comparisons as u64 + 1)
                .map_err(applied_touch_execution_stop)?;
            touches.sort_unstable();
            touches.dedup();
            Ok::<_, crate::contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError>(())
        })
        .map_err(applied_touch_execution_stop)?
        .0?;
    Ok(touches)
}

fn applied_touch_execution_stop(
    cause: impl Into<crate::contracts::execution::denial_cause::RelationalExecutionDenialCause>,
) -> crate::contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError
{
    crate::contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError::execution(
        cause.into().into(),
    )
}
