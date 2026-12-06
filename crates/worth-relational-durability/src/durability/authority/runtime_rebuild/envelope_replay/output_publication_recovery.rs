//! Tail replay re-admits a commit's recorded output publication.
//!
//! A live required-output publication is admitted under application authority
//! that recovery does not hold. What tail replay must reproduce from it
//! follows from what the durable envelope records: the canonical output
//! publication, and the source scopes its current ownership was selected by.
//! Replay installs the recorded publication into the replayed candidate in
//! place of the live installation, so ownership completion derives (and
//! consumes) exactly the recorded record allocations. Envelope parity then
//! binds every replayed ownership row to the durable one, so a recorded
//! publication grants nothing its durable commit did not already publish.
use std::collections::BTreeSet;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasis;
use worth_relational_branch::internal_port::branch::basis_descriptor_owner::RelationalBranchBasisDescriptorOwnerPort as _;
use worth_relational_branch::internal_port::history::data::codec_retirement_closure::authored_cascade::stopped;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::required_output_origin::{
    CanonicalAuthoredRestoration, CanonicalAuthoredRetirement, CanonicalCoupledAuthoredPublication,
    CanonicalCoupledAuthoredSources, CanonicalProducerRetirement, CanonicalRequiredOutputOrigin,
};
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::{
    CanonicalCommitEnvelopeBody, CanonicalCommitEnvelopeBodyFieldsPort as _,
    CanonicalCommitEnvelopeBodyOwnerPort as _,
};
use worth_relational_branch::internal_port::history::data::codec_retirement_closure::{
    authored_cascade::authored_birth,
    history_request::{RetirementHistoryInputs, RuntimeHistoryRequest},
};
use worth_relational_branch::internal_port::history::data::required_output_positions::RequiredOutputPublicationPositions;
use worth_relational_contracts::internal_port::durability::data::{
    recovery_errors::{DurabilityError, RecoveryFailureClass},
    recovery_stop::RelationalRecoveryStop,
};
use worth_relational_contracts::internal_port::identity::data::record_ids::{EntityId, RelationId};
use worth_relational_contracts::internal_port::transactions::data::primitives::RecordRef;

/// The output publication one durable commit recorded, for its replay only.
#[derive(Debug)]
pub struct RecordedOutputPublication {
    origin: Option<Arc<CanonicalRequiredOutputOrigin>>,
    coupled: Option<Arc<CanonicalCoupledAuthoredPublication>>,
    authored_retirement: Option<Arc<CanonicalAuthoredRetirement>>,
    authored_restoration: Option<Arc<CanonicalAuthoredRestoration>>,
    producer_retirement: Option<Arc<CanonicalProducerRetirement>>,
}

impl RecordedOutputPublication {
    /// Readmit the recorded publication against the transaction's recovered predecessor.
    pub fn readmit(
        execution: &ExecutionRequest<'_, '_>,
        durable: &CanonicalCommitEnvelopeBody,
        predecessor: &AdmittedRelationalBranchBasis,
        history: RetirementHistoryInputs<'_>,
        prior_endpoints: impl FnMut(RelationId) -> Result<Option<[EntityId; 2]>, RelationalRecoveryStop>,
    ) -> Result<Option<Self>, RelationalRecoveryStop> {
        let has_publication = durable.owner_required_output_origin().is_some()
            || durable.owner_coupled_authored_publication().is_some()
            || durable.owner_authored_cascade_retirement().is_some()
            || durable.owner_authored_cascade_restoration().is_some()
            || durable.owner_producer_cascade_retirement().is_some();
        if !has_publication {
            return Ok(None);
        }
        let predecessor_relations = authenticate_origins(execution, durable, predecessor, history)?;
        if let Some(retirement) = durable.authored_source_retirement() {
            validate_authored_births(execution, predecessor, history, retirement)?;
        }
        if let Some(event) = durable.owner_coupled_authored_publication() {
            use CanonicalCoupledAuthoredSources::*;
            match &event.sources {
                Settlement {
                    sources,
                    body_commands,
                    ..
                } => {
                    Self::validate_settlement_sources(
                        durable,
                        execution,
                        event,
                        sources,
                        (body_commands, &predecessor_relations),
                        prior_endpoints,
                    )?;
                }
                Edit { sources, .. }
                | MemberEditRetirement { sources, .. }
                | MemberEditRestoration { sources, .. }
                | Retirement { later: sources, .. }
                | Restoration { later: sources, .. } => {
                    authenticate_live_sources(execution, predecessor, sources)?;
                }
            }
        }
        Ok(Some(Self {
            origin: durable.owner_required_output_origin().clone(),
            coupled: durable.owner_coupled_authored_publication().clone(),
            authored_retirement: durable.owner_authored_cascade_retirement().clone(),
            authored_restoration: durable.owner_authored_cascade_restoration().clone(),
            producer_retirement: durable.owner_producer_cascade_retirement().clone(),
        }))
    }

    fn validate_settlement_sources(
        body: &CanonicalCommitEnvelopeBody,
        request: &ExecutionRequest<'_, '_>,
        event: &CanonicalCoupledAuthoredPublication,
        sources: &[EntityId],
        (body_commands, predecessor_relations): (&[u64], &BTreeSet<RelationId>),
        mut prior_endpoints: impl FnMut(
            RelationId,
        )
            -> Result<Option<[EntityId; 2]>, RelationalRecoveryStop>,
    ) -> Result<(), RelationalRecoveryStop> {
        use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::required_output_origin::settlement_body;
        let touched = request
            .run_native_with_checkpoint(|context| {
                // Live admission checked these read commands against their
                // writers. Replay independently rederives the write partition.
                let mut recorded = body_commands.iter().copied().peekable();
                let positions = settlement_body::authored_positions(
                    body,
                    &event.participants,
                    predecessor_relations,
                    |position, _| {
                        while recorded.next_if(|&earlier| earlier < position).is_some() {}
                        Ok(recorded.next_if_eq(&position).is_some())
                    },
                    context,
                )?;
                if positions != body_commands {
                    return Err(worth_relational_contracts::internal_port::transactions::data::outcomes::transaction_commit_error::origin_denial(
                        "canonical settlement command partition omits or misattributes a body command",
                    ));
                }
                let intents = &body.merged_plan.merged_intents;
                settlement_body::touches(context, positions.iter().map(|&position| &intents[position as usize]))
            })
            .map_err(|cause| RelationalRecoveryStop::Request(cause.into()))?
            .0
            .map_err(|cause| {
                let detail = format!("invalid canonical settlement command partition: {cause:?}");
                super::commit_stop::replay_commit_stop(cause, detail)
            })?;
        let roster = || {
            DurabilityError::new(
                RecoveryFailureClass::ReplayFailure,
                "settlement source roster differs from the canonical body's writes",
            )
        };
        let expected = settlement_body::sources(touched, |relation| {
            prior_endpoints(relation)?.ok_or_else(|| RelationalRecoveryStop::from(roster()))
        })?;
        if !expected.into_iter().eq(sources.iter().copied()) {
            return Err(roster().into());
        }
        Ok(())
    }

    /// A coupled publication admits sources only when they predate it.
    pub fn is_coupled(&self) -> bool {
        self.coupled.is_some()
    }

    /// The source scopes the live admission selected current ownership by.
    /// Each recorded shape has exactly one admitted publication form.
    pub fn ownership_seeds(&self, into: &mut Vec<RecordRef>) {
        let mut seed = |scope: EntityId| into.push(RecordRef::Entity(scope));
        if let Some(coupled) = &self.coupled {
            // Use the same distinguished source as live preparation. A
            // settlement records its ordered roster rather than an edit prefix.
            if let Some(subject) = coupled_subject(&coupled.sources) {
                seed(subject);
            }
            // Every participant is an owned Birth or Preserve part.
            for part in &coupled.participants {
                seed(part.origin.meaning.source_scope);
            }
        } else if let Some(restoration) = &self.authored_restoration {
            // Restoration selects the retired publications' original scopes.
            for restored in &restoration.publications {
                let scope = restored.meaning.source_scope;
                seed(
                    restoration
                        .entities
                        .iter()
                        .find(|(_, target)| *target == scope)
                        .map_or(scope, |(original, _)| *original),
                );
            }
        } else if let Some(retirement) = &self.authored_retirement {
            seed(retirement.anchor);
            for (anchor, _) in &retirement.co_anchors {
                seed(*anchor);
            }
        } else if let Some(origin) = &self.origin {
            seed(origin.meaning.source_scope);
        }
    }

    /// Install the recorded publication into the replayed candidate, which
    /// replay never admits one into itself. Like any root readmitted from its
    /// original envelope, the replayed root resolves its route positions from
    /// canonical history rather than from a warm selector.
    pub fn install(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        candidate: &mut CanonicalCommitEnvelopeBody,
    ) -> Result<RequiredOutputPublicationPositions, worth_relational_contracts::internal_port::transactions::data::outcomes::transaction_commit_error::TransactionCommitError> {
        if let Some(group) = &self.coupled
            && let Some(partition) = group.edit_output_partition()
        {
            use worth_relational_contracts::internal_port::transactions::data::outcomes::transaction_commit_error::origin_denial;
            let matches = execution
                .run_native_with_checkpoint(|context| {
                    partition.matches_applied_patch(
                        &group.participants, &candidate.patch.authoritative_record_patches, context,
                    )
                })
                .map_err(worth_relational_branch::internal_port::history::data::canonical_commit_envelope::required_output_origin::retention::origin_request)?
                .0
                .map_err(stopped)?;
            if !matches {
                return Err(origin_denial("coupled edit writer partition differs from replayed writes"));
            }
        }
        *candidate.owner_required_output_origin_mut() = self.origin.clone();
        *candidate.owner_coupled_authored_publication_mut() = self.coupled.clone();
        *candidate.owner_authored_cascade_retirement_mut() = self.authored_retirement.clone();
        *candidate.owner_authored_cascade_restoration_mut() = self.authored_restoration.clone();
        *candidate.owner_producer_cascade_retirement_mut() = self.producer_retirement.clone();
        Ok(RequiredOutputPublicationPositions::unresolved_at(candidate.commit.commit_id))
    }
}

fn authenticate_origins(
    execution: &ExecutionRequest<'_, '_>,
    durable: &CanonicalCommitEnvelopeBody,
    predecessor: &AdmittedRelationalBranchBasis,
    history: RetirementHistoryInputs<'_>,
) -> Result<BTreeSet<RelationId>, RelationalRecoveryStop> {
    let mut predecessor_relations = BTreeSet::new();
    let settlement = durable.owner_coupled_authored_publication().as_ref()
        .is_some_and(|event| event.sources.settlement_sources().is_some());
    let expected = predecessor
        .descriptor()
        .in_canonical_frame()
        .map_err(|_| replay_failure("output publication predecessor cannot be canonicalized"))?;
    execution
        .run_native_with_checkpoint(|context| {
            for origin in durable.output_origins() {
                context.checkpoint(1).map_err(request_stop)?;
                if origin.basis != expected {
                    return Err(replay_failure("output publication basis differs from the recovered predecessor"));
                }
                use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalOutputPublication;
                if origin.source_scope_owned && matches!(
                    origin.publication,
                    CanonicalOutputPublication::Birth
                        | CanonicalOutputPublication::BirthAfterCodecRetirement { .. }
                        | CanonicalOutputPublication::Preserve { .. }
                ) {
                    use worth_relational_contracts::internal_port::publication::patch::data::record_structural_change::RecordStructuralChange;
                    let source = origin.meaning.source_scope;
                    context.checkpoint(durable.patch.authoritative_record_patches.len() as u64).map_err(request_stop)?;
                    let created = durable.patch.authoritative_record_patches.iter().any(|patch| {
                        patch.target == RecordRef::Entity(source) && patch.structural_change == RecordStructuralChange::Created
                    });
                    if !created {
                        require_live_source(execution, predecessor, source)?;
                    }
                }
            }
            worth_relational_branch::internal_port::history::data::codec_retirement_closure::replay_lineage::authenticate(
                execution, durable, predecessor, history,
                settlement.then_some(&mut predecessor_relations), context,
            )
            .map_err(|cause| {
                use worth_relational_branch::internal_port::history::data::codec_retirement_closure::CodecRetirementClosureStop as Stop;
                let mut detail = String::from("invalid output publication source lineage");
                if let Stop::Payload(cause) = &cause {
                    detail = format!("{detail}: {cause}");
                }
                super::commit_stop::replay_commit_stop(stopped(cause), detail)
            })
        })
        .map_err(|stop| RelationalRecoveryStop::Request(stop.into()))?
        .0?;
    Ok(predecessor_relations)
}

fn authenticate_live_sources(
    execution: &ExecutionRequest<'_, '_>,
    predecessor: &AdmittedRelationalBranchBasis,
    sources: &[EntityId],
) -> Result<(), RelationalRecoveryStop> {
    execution
        .run_native_with_checkpoint(|context| {
            for &source in sources {
                context.checkpoint(1).map_err(request_stop)?;
                require_live_source(execution, predecessor, source)?;
            }
            Ok(())
        })
        .map_err(|stop| RelationalRecoveryStop::Request(stop.into()))?
        .0
}

fn require_live_source(
    execution: &ExecutionRequest<'_, '_>,
    predecessor: &AdmittedRelationalBranchBasis,
    source: EntityId,
) -> Result<(), RelationalRecoveryStop> {
    use worth_relational_storage::internal_port::storage::overlay::current_access::CurrentPartitionAccess;
    predecessor
        .demand_head_partition(execution, source.partition_id)
        .map_err(|stop| RelationalRecoveryStop::Request(stop.into()))?;
    let live = predecessor
        .get_current_partition(source.partition_id)
        .and_then(|partition| partition.entity(source))
        .is_some_and(|row| row.is_live());
    live.then_some(())
        .ok_or_else(|| replay_failure("output source is absent from the recovered predecessor"))
}

fn request_stop(stop: worth_execution::MapKernelStop) -> RelationalRecoveryStop {
    RelationalRecoveryStop::Request(worth_execution::WorkCeilingDenial::Stopped(stop).into())
}

fn replay_failure(detail: &'static str) -> RelationalRecoveryStop {
    DurabilityError::new(RecoveryFailureClass::ReplayFailure, detail).into()
}

/// Both standalone retirements and coupled prefixes carry the same authored evidence.
fn validate_authored_births(
    execution: &ExecutionRequest<'_, '_>,
    predecessor: &AdmittedRelationalBranchBasis,
    history: RetirementHistoryInputs<'_>,
    retirement: &CanonicalAuthoredRetirement,
) -> Result<(), RelationalRecoveryStop> {
    let history = RuntimeHistoryRequest::new(history, execution);
    execution
        .run_native_with_checkpoint(|context| {
            let births = std::iter::once((retirement.anchor, retirement.birth))
                .chain(retirement.co_anchors.iter().copied());
            for (anchor, recorded_birth) in births {
                let actual = authored_birth(execution, &history, predecessor, anchor, context)
                    .map_err(|error| {
                        super::commit_stop::replay_commit_stop(
                            error,
                            format!("cannot authenticate authored retirement birth for {anchor:?}"),
                        )
                    })?;
                if actual != recorded_birth {
                    return Err(DurabilityError::new(
                        RecoveryFailureClass::ReplayFailure,
                        format!(
                            "authored retirement birth mismatch for {anchor:?}: recorded {}, recovered {}",
                            recorded_birth.0, actual.0,
                        ),
                    )
                    .into());
                }
            }
            Ok(())
        })
        .map_err(|stop| RelationalRecoveryStop::Request(stop.into()))?
        .0
}

/// The first settlement source or the authored prefix for a coupled group.
fn coupled_subject(sources: &CanonicalCoupledAuthoredSources) -> Option<EntityId> {
    match sources {
        CanonicalCoupledAuthoredSources::Settlement {
            sources,
            dependent_sources,
            ..
        } => sources
            .first()
            .or_else(|| dependent_sources.first())
            .copied(),
        CanonicalCoupledAuthoredSources::Edit { sources, .. }
        | CanonicalCoupledAuthoredSources::MemberEditRetirement { sources, .. }
        | CanonicalCoupledAuthoredSources::MemberEditRestoration { sources, .. } => {
            sources.first().copied()
        }
        CanonicalCoupledAuthoredSources::Retirement { prefix, .. } => Some(prefix.anchor),
        CanonicalCoupledAuthoredSources::Restoration { prefix, .. } => Some(prefix.original_anchor),
    }
}
