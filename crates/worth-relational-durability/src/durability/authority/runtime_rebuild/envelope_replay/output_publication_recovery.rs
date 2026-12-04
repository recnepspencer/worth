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
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasis;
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
use worth_relational_contracts::internal_port::identity::data::record_ids::EntityId;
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
    ) -> Result<Option<Self>, RelationalRecoveryStop> {
        if let Some(retirement) = durable.authored_source_retirement() {
            validate_authored_births(execution, predecessor, history, retirement)?;
        }
        let recorded = Self {
            origin: durable.owner_required_output_origin().clone(),
            coupled: durable.owner_coupled_authored_publication().clone(),
            authored_retirement: durable.owner_authored_cascade_retirement().clone(),
            authored_restoration: durable.owner_authored_cascade_restoration().clone(),
            producer_retirement: durable.owner_producer_cascade_retirement().clone(),
        };
        Ok((recorded.origin.is_some()
            || recorded.coupled.is_some()
            || recorded.authored_retirement.is_some()
            || recorded.authored_restoration.is_some())
        .then_some(recorded))
    }

    /// Recompute settlement sources from the attributed canonical commands and
    /// the predecessor's exact relation endpoints before admitting ownership.
    pub fn validate_settlement_sources(
        &self,
        body: &CanonicalCommitEnvelopeBody,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        mut prior_endpoints: impl FnMut(
            worth_relational_contracts::internal_port::identity::data::record_ids::RelationId,
        ) -> Result<
            Option<[EntityId; 2]>,
            crate::durability::data::RelationalRecoveryStop,
        >,
    ) -> Result<(), crate::durability::data::RelationalRecoveryStop> {
        use crate::durability::data::{DurabilityError, RecoveryFailureClass, RelationalRecoveryStop};
        use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::required_output_origin::settlement_body;
        let Some(event) = &self.coupled else {
            return Ok(());
        };
        let CanonicalCoupledAuthoredSources::Settlement {
            sources,
            body_commands,
            ..
        } = &event.sources
        else {
            return Ok(());
        };
        let touched = request
            .run_native_with_checkpoint(|context| {
                // Live admission checked these read commands against their
                // writers. Replay independently rederives the write partition.
                let mut recorded = body_commands.iter().copied().peekable();
                let positions = settlement_body::authored_positions(
                    body,
                    &event.participants,
                    |position, _| {
                        while recorded.next_if(|&earlier| earlier < position).is_some() {}
                        Ok(recorded.next_if_eq(&position).is_some())
                    },
                    context,
                )?;
                if &positions != body_commands {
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
        candidate: &mut CanonicalCommitEnvelopeBody,
    ) -> RequiredOutputPublicationPositions {
        *candidate.owner_required_output_origin_mut() = self.origin.clone();
        *candidate.owner_coupled_authored_publication_mut() = self.coupled.clone();
        *candidate.owner_authored_cascade_retirement_mut() = self.authored_retirement.clone();
        *candidate.owner_authored_cascade_restoration_mut() = self.authored_restoration.clone();
        *candidate.owner_producer_cascade_retirement_mut() = self.producer_retirement.clone();
        RequiredOutputPublicationPositions::unresolved_at(candidate.commit.commit_id)
    }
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
        CanonicalCoupledAuthoredSources::Edit { sources }
        | CanonicalCoupledAuthoredSources::MemberEditRetirement { sources, .. }
        | CanonicalCoupledAuthoredSources::MemberEditRestoration { sources, .. } => {
            sources.first().copied()
        }
        CanonicalCoupledAuthoredSources::Retirement { prefix, .. } => Some(prefix.anchor),
        CanonicalCoupledAuthoredSources::Restoration { prefix, .. } => Some(prefix.original_anchor),
    }
}
