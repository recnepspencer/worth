//! A settlement verified for a reader at a retained observation.
//!
//! The marks a reader uses are the ones recorded at its own position: marks
//! from later commits do not apply to it. A reader older than the positions
//! the mark image retains has none to read. It compares every source fact
//! and the output witness of the settlement, and of everything that
//! settlement consumed, at its own snapshot.

use super::work_budget::fact_is_current;
use super::*;
use crate::domain_computation::primary_graph::application_attempt::fact::payload::FactSequence;
use worth_query_execution_contracts::facade::ConsumedOutputVerification;

/// Whether a reader at `selected` reads at or after the position `observed`
/// was read at, on the same branch of the same runtime.
pub(crate) fn reads_at_or_after(
    selected: &PositionedRelationalSnapshot,
    observed: &PositionedRelationalSnapshot,
) -> bool {
    selected.runtime_instance_id() == observed.runtime_instance_id()
        && selected.branch_id() == observed.branch_id()
        && selected.version_id() >= observed.version_id()
        && selected.position() >= observed.position()
}

impl ConsumedOutputEvidence {
    /// Compare one settlement's source facts and its output witness at
    /// `snapshot`. `None` when all of them are unchanged there.
    pub(crate) fn compare_own(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        evidence: EvidenceView<'_>,
        direct: bool,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
    ) -> Result<Option<ConsumedOutputVerification>, ConsumedOutputVerificationStop> {
        let Some(source_facts) = evidence.source_facts else {
            return Ok(Some(ConsumedOutputVerification::ChangedUpstream));
        };
        Self::compare_facts(
            execution,
            source_facts,
            None,
            evidence.native_output_witness.map(Arc::as_ref),
            direct,
            runtime,
            snapshot,
        )
    }

    pub(crate) fn compare_facts(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source_facts: &crate::domain_computation::primary_graph::output_lineage::ComparableSourceFacts,
        output_facts: Option<&[WorthQueryApplicationObservedFact]>,
        witness: Option<&OnceLock<SealedNativeOutputWitness>>,
        direct: bool,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
    ) -> Result<Option<ConsumedOutputVerification>, ConsumedOutputVerificationStop> {
        for (ordinal, fact) in source_facts.iter().enumerate() {
            if !fact_is_current(execution, fact, runtime, snapshot)? {
                return Ok(Some(if direct {
                    ConsumedOutputVerification::ChangedDirectFact(ordinal)
                } else {
                    ConsumedOutputVerification::ChangedUpstream
                }));
            }
        }
        if let Some(output_facts) = output_facts {
            for fact in output_facts {
                if !fact_is_current(execution, fact, runtime, snapshot)? {
                    return Ok(Some(ConsumedOutputVerification::ChangedOutput));
                }
            }
        } else if let Some(witness) = witness {
            let witness = witness
                .get()
                .ok_or(ConsumedOutputVerificationStop::Unavailable)?;
            if !witness.unchanged_in(runtime, snapshot, execution).map_err(
                worth_query_execution_contracts::facade::ConsumedOutputVerificationStop::from,
            )? {
                return Ok(Some(ConsumedOutputVerification::ChangedOutput));
            }
        }
        Ok(None)
    }

    /// A changed accepted consumer may disclose a new dependency set before
    /// following its old pending edges. Consumed native content remains the
    /// child's evidence; only a disjoint changed fact can reject those edges.
    /// This comparison grants no currentness.
    pub(crate) fn own_evidence_is_current(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        facts: &(impl FactSequence + ?Sized),
        consumed: &[ConsumedOutputEvidence],
        witness: &SealedNativeOutputWitness,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
    ) -> Result<bool, ConsumedOutputVerificationStop> {
        for fact in facts.iter() {
            let mut child_content = false;
            for child in consumed {
                let witness = child
                    .recorded()
                    .native_output_witness
                    .as_ref()
                    .and_then(|cell| cell.get())
                    .ok_or(ConsumedOutputVerificationStop::Unavailable)?;
                if witness.covers_content_fact(fact).map_err(
                    worth_query_execution_contracts::facade::ConsumedOutputVerificationStop::from,
                )? {
                    child_content = true;
                    break;
                }
            }
            if !child_content && !fact_is_current(execution, fact, runtime, snapshot)? {
                return Ok(false);
            }
        }
        witness
            .unchanged_in(runtime, snapshot, execution)
            .map_err(worth_query_execution_contracts::facade::ConsumedOutputVerificationStop::from)
    }

    /// Verify the settlement a reader at a retained observation selected, at
    /// that reader's own position. The lineage row it selected may be older
    /// than the row recorded at its observation, which retention has since
    /// released; the reader never takes it on its position alone. Both the
    /// marked and the full comparison are paid from the reader's meter.
    pub fn verify_at_observation(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        identity: &Arc<RecordedSettlementIdentity>,
        source_facts: &crate::domain_computation::primary_graph::output_lineage::ComparableSourceFacts,
        upstream: &[ConsumedOutputEvidence],
        verification_requirement: Option<FullVerificationReason>,
        native_output_witness: &Arc<OnceLock<SealedNativeOutputWitness>>,
        owner: &SourceInvalidationOwner,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
        selected: &PositionedRelationalSnapshot,
    ) -> Result<ConsumedOutputVerification, ConsumedOutputVerificationStop> {
        Self::observe_at_observation(
            execution,
            identity,
            source_facts,
            upstream,
            verification_requirement,
            native_output_witness,
            owner,
            runtime,
            snapshot,
            selected,
        )
        .and_then(super::driving)
    }

    pub(crate) fn observe_at_observation(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        identity: &Arc<RecordedSettlementIdentity>,
        source_facts: &crate::domain_computation::primary_graph::output_lineage::ComparableSourceFacts,
        upstream: &[ConsumedOutputEvidence],
        verification_requirement: Option<FullVerificationReason>,
        native_output_witness: &Arc<OnceLock<SealedNativeOutputWitness>>,
        owner: &SourceInvalidationOwner,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
        selected: &PositionedRelationalSnapshot,
    ) -> Result<ConsumedOutputVerification, ConsumedOutputVerificationStop> {
        let marked = Self::observe_candidate_at(
            execution,
            identity,
            source_facts,
            upstream,
            verification_requirement,
            native_output_witness,
            selected,
            owner,
            runtime,
            snapshot,
            selected,
        );
        if marked != Err(ConsumedOutputVerificationStop::Unavailable) {
            return marked;
        }
        // No marks are retained for this position.
        Self::compare_in_full(
            execution,
            EvidenceView {
                identity,
                source_facts: Some(source_facts),
                upstream,
                verification_requirement,
                native_output_witness: Some(native_output_witness),
                selected_native_root: selected,
            },
            runtime,
            snapshot,
            selected,
        )
    }

    pub(crate) fn compare_in_full<'a>(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        root: EvidenceView<'a>,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
        selected: &PositionedRelationalSnapshot,
    ) -> Result<ConsumedOutputVerification, ConsumedOutputVerificationStop> {
        let mut pending = Vec::new();
        let mut visited = OrdSet::new();

        reserve_pending(&mut pending, 1)?;
        pending.push((root, true));
        while let Some((evidence, direct)) = pending.pop() {
            if visited.contains(evidence.identity) {
                continue;
            }
            visited.insert(Arc::clone(evidence.identity));
            if !reads_at_or_after(selected, evidence.selected_native_root) {
                return Ok(ConsumedOutputVerification::Unaligned);
            }
            let changed = Self::compare_own(execution, evidence, direct, runtime, snapshot)?;
            if let Some(changed) = changed {
                return Ok(changed);
            }

            reserve_pending(&mut pending, evidence.upstream.len())?;
            pending.extend(
                evidence
                    .upstream
                    .iter()
                    .map(|upstream| (EvidenceView::from(upstream), false)),
            );
        }
        Ok(ConsumedOutputVerification::Current)
    }
}

mod court_doors_for_test;
