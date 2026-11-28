//! Bounded correlation of authoritative writebacks with their own publications.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use worth_relational::facade::{
    history::{BranchId, CommitId},
    publication::PatchStreamPosition,
};

use super::BridgeWritebackLoopDisposition as Disposition;
use crate::facade::RuntimeBridge;

const ORIGIN_CAPACITY: usize = 256;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BridgeCommittedWritebackOrigin {
    pub branch: BranchId,
    pub commit: CommitId,
    pub position: PatchStreamPosition,
    pub effect_digest: Arc<str>,
    pub writeback_key: Arc<str>,
    pub(crate) conditional_key: Option<Arc<str>>,
}

impl BridgeCommittedWritebackOrigin {
    pub fn from_commit(
        receipt: &worth_relational::facade::history::RelationalCommitReceipt,
        position: PatchStreamPosition,
        request: &crate::facade::TruthWritebackRequest,
    ) -> Self {
        Self {
            branch: receipt.branch_id.clone(),
            commit: receipt.commit_id,
            position,
            effect_digest: request.effect_intent().digest().into(),
            writeback_key: request.idempotency_key().into(),
            conditional_key: request.conditional_key().cloned(),
        }
    }
}

#[derive(Default)]
pub(crate) struct CommittedWritebackOrigins(Mutex<VecDeque<BridgeCommittedWritebackOrigin>>);

impl CommittedWritebackOrigins {
    fn record(&self, origin: BridgeCommittedWritebackOrigin) {
        let mut origins = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if origins.len() == ORIGIN_CAPACITY {
            origins.pop_front();
        }
        origins.push_back(origin);
    }
}

impl RuntimeBridge {
    pub fn record_committed_writeback_origin(&self, origin: BridgeCommittedWritebackOrigin) {
        self.committed_writebacks.record(origin);
    }

    pub(crate) fn correlate_committed_writeback(
        &self,
        (branch, commit, position): &(BranchId, CommitId, PatchStreamPosition),
        key: &str,
        effect_digest: &str,
    ) -> Disposition {
        let origins = self
            .committed_writebacks
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let origin = origins.iter().rev().find(|origin| {
            origin.branch == *branch
                && origin.commit == *commit
                && origin.position == *position
                && origin.conditional_key.as_deref() == Some(key)
        });
        match origin {
            None => Disposition::AllowAuthoritativeAttempt,
            Some(origin) if origin.effect_digest.as_ref() == effect_digest => {
                Disposition::CanonicalNoop
            }
            Some(_) => Disposition::RejectAsUnsafeFeedback,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_ring_retains_only_the_latest_256_publications_in_fifo_order() {
        let origins = CommittedWritebackOrigins::default();
        for position in 1..=300 {
            origins.record(BridgeCommittedWritebackOrigin {
                branch: BranchId("main".to_owned()),
                commit: CommitId(position),
                position: PatchStreamPosition(position),
                effect_digest: Arc::from("effect"),
                writeback_key: Arc::from("writeback"),
                conditional_key: None,
            });
            assert!(origins.0.lock().unwrap().len() <= 256);
        }
        let positions: Vec<_> = origins
            .0
            .lock()
            .unwrap()
            .iter()
            .map(|origin| origin.position.0)
            .collect();
        assert!(positions.into_iter().eq(45..=300));
    }
}
