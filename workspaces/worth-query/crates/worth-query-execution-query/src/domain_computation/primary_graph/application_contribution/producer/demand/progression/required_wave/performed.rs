//! One public advance retains each published member's exact decision input.
//!
//! Native publication coordinates never confer another turn. A new Fresh
//! permission exists only after a changed source meaning or changed decision
//! facts/consumed output evidence, compared by their existing owners.
use super::super::super::super::execution::ProducerExecutionStop;
use super::*;
use crate::domain_computation::primary_graph::application_output_demand::WorthQueryOutputDemandKey;
use crate::domain_computation::primary_graph::application_query::WorthQueryObservedSourceEpoch;
use crate::domain_computation::primary_graph::output_lineage::AcceptedCurrentCandidate;
use crate::domain_computation::primary_graph::product_operation::WorthQuerySelectedProductOperation;
use crate::domain_computation::primary_graph::shared_request_basis::SharedSelectedProductOperation;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;

pub struct PerformedMembers {
    entries: Vec<PerformedMember>,
    // Counts new committed producer publications, not checkpoint delivery or replay.
    commit_generation: u64,
}
struct PerformedMember {
    key: WorthQueryOutputDemandKey,
    successor: Option<Box<WorthQueryOutputDemandKey>>,
    source: WorthQueryObservedSourceEpoch,
    input: CapturedDecisionInput,
    performed: bool,
    accepted: bool,
    published_at: u64,
}

/// Only this owner can mint permission to enter the authoritative Fresh path.
/// Private fields make constructing an unchecked permission outside this
/// module impossible, including from NeedsDisclosure or a rejoined Ready.
pub struct FreshReadiness {
    member: usize,
}

/// Publication permission for an attached member key. Ordinary execution
/// keeps its key; selected execution must attach the actual admitted successor.
pub struct PublicationReadiness {
    member: usize,
}

mod captured_input;
pub mod certification;
pub use certification::certify_required_ready;
pub use certification::CurrentBasis;
pub use certification::CurrentProof;
mod member_keys;
use captured_input::CapturedDecisionInput;
pub mod ordinary;
pub mod publication;
pub mod reinspection;
pub use ordinary::DecisionInput;
pub use reinspection::InspectionStamp;
pub use reinspection::ReinspectionCredit;

impl PerformedMembers {
    pub fn start() -> Self {
        Self {
            entries: Vec::new(),
            commit_generation: 0,
        }
    }

    pub fn performed_keys(&self) -> impl Iterator<Item = &WorthQueryOutputDemandKey> {
        self.entries
            .iter()
            .filter(|entry| entry.performed || entry.accepted)
            .map(|entry| entry.successor.as_deref().unwrap_or(&entry.key))
    }

    /// The first exact accepted cell after a Fresh attempt seals its performed
    /// facts and consumed identities. The record survives every wave reselect.
    pub fn capture(
        &mut self,
        key: &WorthQueryOutputDemandKey,
        candidate: &Result<
            Option<AcceptedCurrentCandidate>,
            worth_query_execution_contracts::facade::FullVerificationReason,
        >,
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        for entry in &mut self.entries {
            if entry.names(key) && entry.performed && entry.input.is_uncaptured() {
                entry.input = CapturedDecisionInput::capture(candidate);
            }
        }
        Ok(())
    }

    pub fn fresh<Schema: ApplicationSchema + 'static>(
        &mut self,
        request_execution: &worth_execution::ExecutionRequest<'_, '_>,
        key: &WorthQueryOutputDemandKey,
        source: WorthQueryObservedSourceEpoch,
        runtime: &DecisionInput<'_, '_, '_, Schema>,
    ) -> Result<Option<FreshReadiness>, ProducerExecutionStop> {
        for (index, entry) in self.entries.iter_mut().enumerate() {
            if !entry.names(key) {
                continue;
            }
            if !entry.performed {
                entry.source = source;
                return Ok(Some(FreshReadiness { member: index }));
            }
            let changed = if !entry.source.same_semantic_source(&source) {
                true
            } else {
                match &entry.input {
                    CapturedDecisionInput::Accepted(input) => {
                        runtime.changed(request_execution, input)?
                    }
                    CapturedDecisionInput::Withheld | CapturedDecisionInput::Uncaptured => false,
                }
            };
            if !changed {
                return Ok(None);
            }

            entry.source = source;
            entry.input = CapturedDecisionInput::Uncaptured;
            entry.performed = false;
            return Ok(Some(FreshReadiness { member: index }));
        }

        if self.entries.len() == self.entries.capacity() {
            let next = self.entries.capacity().saturating_mul(2).max(1);

            let mut replacement = Vec::new();
            replacement
                .try_reserve_exact(next)
                .map_err(|_| capacity_denial())?;
            if replacement.capacity() < next {
                return Err(capacity_denial().into());
            }
            replacement.append(&mut self.entries);
            self.entries = replacement;
        }
        let index = self.entries.len();

        self.entries.push(PerformedMember {
            key: key.clone(),
            successor: None,
            source,
            input: CapturedDecisionInput::Uncaptured,
            performed: false,
            accepted: false,
            published_at: 0,
        });
        Ok(Some(FreshReadiness { member: index }))
    }
}

pub struct SelectedDecisionInput<'a, 'runtime, Schema> {
    pub shared:
        &'a SharedSelectedProductOperation<WorthQuerySelectedProductOperation<'runtime, Schema>>,
    pub positioned: &'a PositionedRelationalSnapshot,
    pub runtime: &'a dyn crate::ports::ApplicationRuntimeRef<Schema>,
}
impl<Schema: ApplicationSchema + 'static> SelectedDecisionInput<'_, '_, Schema> {
    fn changed(
        &self,
        request_execution: &worth_execution::ExecutionRequest<'_, '_>,
        input: &AcceptedCurrentCandidate,
    ) -> Result<bool, ProducerExecutionStop> {
        let graph = &self
            .runtime
            .runtime_inner()
            .runtime
            .primary_provider
            .graph_ref();
        graph
            .with_runtime(request_execution, |runtime| {
                input.decision_input_changed_at(
                    request_execution,
                    &graph.source_owner_ref().invalidation_owner,
                    runtime,
                    self.shared
                        .selected()
                        .request_basis()
                        .application_basis()
                        .snapshot_handle(),
                    self.positioned,
                )
            })
            .map_err(|stop| {
                super::super::super::super::execution::ready_currentness_denial("", stop)
            })
    }
}

mod court_doors_for_test {
    use super::*;

    impl PerformedMembers {
        #[doc(hidden)]
        pub fn fresh_for_test<Schema: ApplicationSchema + 'static>(
            &mut self,
            request_execution: &worth_execution::ExecutionRequest<'_, '_>,
            key: &WorthQueryOutputDemandKey,
            source: WorthQueryObservedSourceEpoch,
            runtime: &DecisionInput<'_, '_, '_, Schema>,
        ) -> Result<Option<FreshReadiness>, ProducerExecutionStop> {
            Self::fresh::<Schema>(self, request_execution, key, source, runtime)
        }
    }
}
