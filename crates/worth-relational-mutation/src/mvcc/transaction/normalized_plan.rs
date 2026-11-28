//! Independent normalized-plan data and its original request reservation.
use crate::contracts::transactions::data::intents::mutation_intent::MutationIntent;
use crate::contracts::transactions::data::outcomes::plan_artifacts::MergedCommitPlan;
use crate::contracts::transactions::data::outcomes::transaction_commit_error::{
    TransactionCommitError, TransactionCommitErrorOwnerPort as _,
};
use crate::contracts::transactions::data::primitives::{TransactionId, WorkerIntentBatch};
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
pub mod coupled_suffix;

#[derive(Debug)]
pub struct OwnedNormalizedPlan {
    plan: MergedCommitPlan,
    later_batch_starts: Vec<usize>,
    _memory: Option<ExecutionMemoryReservation>,
    _shared_memory: Option<ExecutionMemoryReservation>,
    _composition_memory: Option<ExecutionMemoryReservation>,
}

impl OwnedNormalizedPlan {
    pub fn empty(transaction_id: TransactionId) -> Self {
        Self {
            plan: MergedCommitPlan {
                transaction_id,
                merged_intents: Vec::new(),
            },
            later_batch_starts: Vec::new(),
            _memory: None,
            _shared_memory: None,
            _composition_memory: None,
        }
    }

    pub(crate) fn retain_composed_patches(&mut self, funding: Option<ExecutionMemoryReservation>) {
        self._composition_memory = funding;
    }

    pub fn plan(&self) -> &MergedCommitPlan {
        &self.plan
    }

    pub(crate) fn later_batch_starts(&self) -> &[usize] {
        &self.later_batch_starts
    }

    /// The plan has consumed worker origins and now enters canonical order.
    pub fn canonicalize_intents(&mut self) {
        self.later_batch_starts.clear();
        self.plan.merged_intents.sort_by_key(
            crate::contracts::transactions::data::canonical_intent_key::canonical_intent_key,
        );
    }

    pub fn intents_mut(&mut self) -> &mut Vec<MutationIntent> {
        &mut self.plan.merged_intents
    }

    pub fn copy_for_request(
        plan: &MergedCommitPlan,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, TransactionCommitError> {
        request.consult().map_err(request_denial)?;
        let memory = reserve_copy(request, intent_bytes(&plan.merged_intents))?;
        Ok(Self {
            plan: plan.clone(),
            later_batch_starts: Vec::new(),
            _memory: memory,
            _shared_memory: None,
            _composition_memory: None,
        })
    }

    pub fn shared_copy_for_request(
        plan: &MergedCommitPlan,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<std::sync::Arc<Self>, TransactionCommitError> {
        let bytes = std::alloc::Layout::new::<[usize; 2]>()
            .extend(std::alloc::Layout::new::<Self>())
            .ok()
            .and_then(|(layout, _)| u64::try_from(layout.pad_to_align().size()).ok())
            .ok_or_else(copy_overflow)?;
        let backing = request
            .reserve_retained_memory(bytes)
            .map_err(request_denial)?;
        let mut owned = Self::copy_for_request(plan, request)?;
        owned._shared_memory = backing;
        Ok(std::sync::Arc::new(owned))
    }

    pub fn copy_batches(
        transaction_id: TransactionId,
        batches: &[WorkerIntentBatch],
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, TransactionCommitError> {
        request.consult().map_err(request_denial)?;
        let count = batches.iter().try_fold(0usize, |count, batch| {
            count.checked_add(batch.intents.len())
        });
        let boundaries = batches
            .iter()
            .filter(|batch| !batch.intents.is_empty())
            .count()
            .saturating_sub(1);
        let bytes = count.and_then(|count| {
            let backing =
                slots::<MutationIntent>(count)?.checked_add(slots::<usize>(boundaries)?)?;
            batches
                .iter()
                .flat_map(|batch| &batch.intents)
                .try_fold(backing, |bytes, intent| {
                    bytes.checked_add(intent.copy_storage_bytes()?)
                })
        });
        let memory = reserve_copy(request, bytes)?;
        let mut intents = Vec::with_capacity(count.ok_or_else(copy_overflow)?);
        let mut later_batch_starts = Vec::with_capacity(boundaries);
        for batch in batches {
            if !batch.intents.is_empty() && !intents.is_empty() {
                later_batch_starts.push(intents.len());
            }
            for intent in &batch.intents {
                request.consult().map_err(request_denial)?;
                intents.push(intent.clone());
            }
        }
        Ok(Self {
            plan: MergedCommitPlan {
                transaction_id,
                merged_intents: intents,
            },
            later_batch_starts,
            _memory: memory,
            _shared_memory: None,
            _composition_memory: None,
        })
    }

    // Ordinary preview rollback snapshots remain explicitly outside controlled
    // copy admission. This does not clone the source owner's reservation.
    pub fn copy_for_ordinary_preview(&self) -> Self {
        Self {
            plan: self.plan.clone(),
            later_batch_starts: Vec::new(),
            _memory: None,
            _shared_memory: None,
            _composition_memory: None,
        }
    }
}

pub fn intent_bytes(intents: &[MutationIntent]) -> Option<usize> {
    intents
        .iter()
        .try_fold(slots::<MutationIntent>(intents.len())?, |bytes, intent| {
            bytes.checked_add(intent.copy_storage_bytes()?)
        })
}

pub fn slots<T>(count: usize) -> Option<usize> {
    Some(std::alloc::Layout::array::<T>(count).ok()?.size())
}

pub fn reserve_copy(
    request: &ExecutionRequest<'_, '_>,
    bytes: Option<usize>,
) -> Result<Option<ExecutionMemoryReservation>, TransactionCommitError> {
    request.consult().map_err(request_denial)?;
    let bytes = bytes
        .and_then(|bytes| u64::try_from(bytes).ok())
        .ok_or_else(copy_overflow)?;
    request
        .reserve_retained_memory(bytes)
        .map_err(request_denial)
}

pub fn request_denial(cause: worth_execution::WorkCeilingDenial) -> TransactionCommitError {
    TransactionCommitError::execution(cause.into())
}

pub(crate) use crate::contracts::transactions::data::copy_denial::copy_overflow;
