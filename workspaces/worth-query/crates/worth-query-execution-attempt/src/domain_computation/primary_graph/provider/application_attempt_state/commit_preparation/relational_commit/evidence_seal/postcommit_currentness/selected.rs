//! Selected native revision resolution against a distinct normalized body.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StorageControl;
use crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StoreDenial;
use crate::domain_computation::primary_graph::application_checkpoint::facts::NativeFactPatchBuilder;
use crate::domain_computation::primary_graph::output_lineage::invalidation::PostconditionCarry;
use worth_execution::ChargedBytes;
use worth_execution::ExecutionArray;
use worth_execution::ExecutionArrayBuilder;
use worth_execution::ExecutionMemoryReservation;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;

type Endpoints =
    crate::domain_computation::primary_graph::WorthQueryApplicationSourceAdjacencyEndpoints;
pub struct SelectedRebase {
    facts: FactPayload,
    posting_basis: Option<
        crate::domain_computation::primary_graph::output_lineage::invalidation::PostingRebaseBasis,
    >,
    ordinals: im::OrdSet<usize>,
    moved: Arc<[usize]>,
    endpoints: Option<ExecutionArray<(usize, Option<Endpoints>)>>,
    payload_bytes: u64,
    actions: ExecutionArrayBuilder<resolution::PreparedFactRebase>,
    superseded: ExecutionArrayBuilder<Option<usize>>,
    patch: NativeFactPatchBuilder,
    _resolution_memory: Option<ExecutionMemoryReservation>,
}
impl SelectedRebase {
    pub(super) fn original_facts(&self) -> (&FactPayload, &[usize]) {
        (&self.facts, &self.moved)
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare(
        facts: FactPayload,
        moved: Arc<[usize]>,
        carry: PostconditionCarry,
        ordinals: im::OrdSet<usize>,
        posting_basis: crate::domain_computation::primary_graph::output_lineage::invalidation::PostingRebaseBasis,

        control: StorageControl<'_, '_>,
    ) -> Result<Self, PreparedRebaseDenial> {
        control.check_live()?;
        let payload_bytes = carry
            .unchanged_payload_bytes(&ordinals)
            .map_err(PreparedRebaseDenial::Admission)?;
        let suffix = facts.slice(carry.prefix()..facts.len());
        let base = carry
            .baseline()
            .slice(0..carry.prefix())
            .append_completed(suffix, control)?;
        let mut prepared =
            Self::prepare_body(facts, moved, base, payload_bytes, ordinals, control)?;
        prepared.posting_basis = Some(posting_basis);
        Ok(prepared)
    }
    pub(super) fn prepare_full(
        facts: FactPayload,
        moved: Arc<[usize]>,
        control: StorageControl<'_, '_>,
    ) -> Result<Self, PreparedRebaseDenial> {
        control.check_live()?;
        let mut ordinals = im::OrdSet::new();
        for ordinal in 0..facts.len() {
            control.check_live()?;
            ordinals.insert(ordinal);
        }
        Self::prepare_body(facts.clone(), moved, facts, 0, ordinals, control)
    }
    #[allow(clippy::too_many_arguments)]
    fn prepare_body(
        facts: FactPayload,
        moved: Arc<[usize]>,
        base: FactPayload,
        payload_bytes: u64,
        ordinals: im::OrdSet<usize>,
        control: StorageControl<'_, '_>,
    ) -> Result<Self, PreparedRebaseDenial> {
        let patch = base.prepare_native_patch(&ordinals, control)?;
        let mut bytes = 0u64;
        for &ordinal in &ordinals {
            control.check_live()?;
            fact_verification_observation::rebase_preparation();
            bytes = bytes
                .checked_add(
                    facts[ordinal]
                        .additional_charged_bytes()
                        .checked_mul(2)
                        .ok_or(StoreDenial::Representability)?,
                )
                .ok_or(StoreDenial::Representability)?;
        }
        let memory = control.policy().reserve_memory(bytes);
        control.check_live()?;
        let memory = memory?;
        let mut endpoints = ExecutionArrayBuilder::allocate(ordinals.len(), control.policy())?;
        for &ordinal in &ordinals {
            control.check_live()?;
            fact_verification_observation::rebase_preparation();
            endpoints.push((
                ordinal,
                adjacency::prepare_endpoints(&facts[ordinal], control)?,
            ))?;
        }
        let actions = ExecutionArrayBuilder::allocate(ordinals.len(), control.policy())?;
        let superseded = ExecutionArrayBuilder::allocate(ordinals.len(), control.policy())?;
        Ok(Self {
            facts,
            posting_basis: None,
            ordinals,
            moved,
            endpoints: Some(endpoints.seal()?),
            payload_bytes,
            actions,
            superseded,
            patch,
            _resolution_memory: memory,
        })
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn rebase(
        mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
        retired: &BTreeSet<EntityId>,
        producer: bool,
        predecessor: Option<&worth_relational::facade::mvcc::RelationalRequiredOutputPublication>,

        control: StorageControl<'_, '_>,
    ) -> RebasedSourceFacts {
        let mut failure = None;
        let mut own = OwnEffectOnReads::NONE_ASKED;
        if !self.moved.is_empty() {
            own = own.join(OwnEffect::Moved);
        }
        let endpoints = self
            .endpoints
            .take()
            .expect("prepared selected endpoints")
            .into_iter();
        for (ordinal, endpoints) in endpoints {
            fact_verification_observation::rebase_resolution();
            let fact = &self.facts[ordinal];
            if failure.is_some() && !resolution::reads_source(fact) {
                continue;
            }
            let prepared = resolution::PreparedFactRebase::prepare(
                runtime,
                execution,
                snapshot,
                fact,
                retired,
                producer,
                predecessor,
                endpoints,
            );
            match prepared {
                Err(stop) => {
                    return RebasedSourceFacts::VerificationRequired {
                        reason: match failure {
                            Some(reason) => reason,
                            None => RebaseVerificationFailure::admission_denied(stop),
                        },
                        own_effect: self.unanswered(ordinal, producer, own, OwnEffect::Moved),
                    }
                }
                Ok(Err(reason))
                    if matches!(reason.reason(), RebaseVerificationReason::Execution(_)) =>
                {
                    return RebasedSourceFacts::VerificationRequired {
                        reason,
                        own_effect: self.unanswered(ordinal, producer, own, OwnEffect::Undecidable),
                    }
                }
                Ok(Err(reason)) => {
                    let reason = reason.at_fact(ordinal);
                    if producer && resolution::reads_source(fact) {
                        own = own.join(OwnEffect::Undecidable);
                    }
                    failure.get_or_insert(reason);
                }
                Ok(Ok(action)) => {
                    if matches!(action, resolution::PreparedFactRebase::KeepSuperseded) {
                        own = own.join(OwnEffect::Moved);
                    }
                    if failure.is_none()
                        && let Err(cause) = self.actions.push(action)
                    {
                        // A stopped funded action slot can precede later source
                        // questions. Never classify those unasked reads Current.
                        let own =
                            self.unanswered(ordinal + 1, producer, own, OwnEffect::Undecidable);
                        return rebase_walk::storage_stopped(cause, own);
                    }
                }
            }
        }
        if let Some(reason) = failure {
            return RebasedSourceFacts::VerificationRequired {
                reason,
                own_effect: own,
            };
        }
        let actions = match self.actions.seal() {
            Ok(actions) => actions,
            Err(cause) => return rebase_walk::storage_stopped(cause, own),
        };
        let mut superseded_count = 0usize;
        for (&ordinal, action) in self.ordinals.iter().zip(actions) {
            let moved = matches!(action, resolution::PreparedFactRebase::KeepSuperseded)
                || self.moved.binary_search(&ordinal).is_ok();
            superseded_count += usize::from(moved);
            if let Err(cause) = self.superseded.push(moved.then_some(ordinal)) {
                return rebase_walk::storage_stopped(cause, own);
            }
            if let Err(cause) = control.check_live() {
                return storage_stop(cause, own);
            }
            // Temporary deep clone is covered by pre-effect resolution memory;
            // patch replacement separately holds its surviving deep grant.
            let replacement = action.apply(self.facts[ordinal].clone());
            let added = worth_execution::ChargedBytes::additional_charged_bytes(&replacement);
            self.payload_bytes = match self.payload_bytes.checked_add(added) {
                Some(bytes) => bytes,
                None => return storage_stop(StoreDenial::Representability, own),
            };
            if let Err(cause) = self.patch.replace(ordinal, &replacement, control) {
                return storage_stop(cause, own);
            }
        }
        let facts = match self.patch.seal(control) {
            Ok(facts) => facts,
            Err(cause) => return storage_stop(cause, own),
        };
        let ordinals = match self.superseded.seal() {
            Ok(ordinals) => Arc::new(ordinals),
            Err(cause) => return rebase_walk::storage_stopped(cause, own),
        };
        let posting_continuation = match self.posting_basis {
            None => None,
            Some(basis) => {
                let after = match runtime.read_truth().positioned_snapshot(snapshot) {
                    Ok(after) => after,
                    Err(_) => {
                        if let Err(interrupted) = control.check_live() {
                            return storage_stop(interrupted, own);
                        }
                        let reason = RebaseVerificationFailure::native_unavailable();
                        return RebasedSourceFacts::VerificationRequired {
                            reason,
                            own_effect: own,
                        };
                    }
                };
                match basis.seal(facts.clone(), after, control) {
                    Ok(completed) => Some(completed),
                    Err(stop) => return storage_stop(stop, own),
                }
            }
        };
        RebasedSourceFacts::Cached {
            posting_continuation,
            facts,
            payload_bytes: self.payload_bytes,
            ordinals,
            superseded_count,
        }
    }
    fn unanswered(
        &self,
        first: usize,
        producer: bool,
        own: OwnEffectOnReads,
        effect: OwnEffect,
    ) -> OwnEffectOnReads {
        if producer
            && self.ordinals.range(first..).any(|ordinal| {
                fact_verification_observation::rebase_unanswered();
                resolution::reads_source(&self.facts[*ordinal])
            })
        {
            own.join(effect)
        } else {
            own
        }
    }
}
fn storage_stop(cause: StoreDenial, own_effect: OwnEffectOnReads) -> RebasedSourceFacts {
    use worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption as Stop;
    let reason = match cause {
        StoreDenial::ExecutionRequest(cause) => RebaseVerificationFailure::execution(cause.into()),
        StoreDenial::Allocation(cause) => return rebase_walk::storage_stopped(cause, own_effect),
        StoreDenial::RequestInterruption(stop) => RebaseVerificationFailure::execution(match stop {
            Stop::Cancelled => worth_relational::facade::transactions::RelationalExecutionDenialCause::Cancelled,
            Stop::DeadlineExceeded => worth_relational::facade::transactions::RelationalExecutionDenialCause::DeadlineElapsed,
        }),
        _ => RebaseVerificationFailure::native_unavailable(),
    };
    RebasedSourceFacts::VerificationRequired { reason, own_effect }
}

pub mod court_doors_for_test;
