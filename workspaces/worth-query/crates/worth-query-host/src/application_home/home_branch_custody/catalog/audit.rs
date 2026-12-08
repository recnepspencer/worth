//! Paged audit reads from the authenticated journal prefix and the live tail.
use std::sync::PoisonError;
use std::time::Duration;

use worth_execution::ExecutionRequest;

use super::{Denial, HomeBranchAudit, HomeBranchCustody};
use crate::application_home::home_branch_custody::{
    record::MAXIMUM_FRAME_BYTES, record_decode::decode,
};

impl HomeBranchCustody {
    /// Read a page in audit sequence order. The checkpoint covers the prefix's
    /// count, and journal frames carry that count for indexed seeks.
    pub fn audit_after(
        &self,
        request: &ExecutionRequest<'_, '_>,
        after: usize,
        limit: usize,
    ) -> Result<Vec<HomeBranchAudit>, Denial> {
        let (prefix, cut, tail) = self.read(|ledger| {
            let (prefix, cut, audit) = ledger.audit_tail();
            let first = after.saturating_sub(prefix).min(audit.len());
            let end = after
                .saturating_add(limit)
                .saturating_sub(prefix)
                .min(audit.len());
            Ok((prefix, cut, audit[first..end].to_vec()))
        })?;
        if limit == 0 || after >= prefix {
            return Ok(tail);
        }
        let mut page = Vec::new();
        let mut low = 1;
        for sequence in after + 1..=after.saturating_add(limit).min(prefix) {
            let (position, audit) = self.seek_audit(request, (low, cut), sequence as u64)?;
            page.push(audit);
            low = position.checked_add(1).ok_or(Denial::Malformed)?;
        }
        page.extend(tail);
        Ok(page)
    }

    fn seek_audit(
        &self,
        request: &ExecutionRequest<'_, '_>,
        (mut low, mut high): (u64, u64),
        sequence: u64,
    ) -> Result<(u64, HomeBranchAudit), Denial> {
        let journal = self.journal.as_ref().ok_or(Denial::OwnerUnavailable)?;
        let read = |at| {
            let frame = journal
                .read_frame(request, at, MAXIMUM_FRAME_BYTES)?
                .ok_or(Denial::Malformed)?;
            decode(self.home, at, &frame)
        };
        while low < high {
            let mid = low + (high - low) / 2;
            if read(mid)?.0 < sequence {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let (count, record) = read(low)?;
        match (count == sequence, record.audit()) {
            (true, Some(audit)) => Ok((low, audit.clone())),
            _ => Err(Denial::Malformed),
        }
    }

    pub fn audit_len(&self) -> Result<usize, Denial> {
        self.read(|ledger| Ok(ledger.audit_count()))
    }

    /// A watch starts at the live tail. It reads one record after `seen`,
    /// waiting until that record arrives or the timeout passes.
    pub fn wait_for_audit(
        &self,
        seen: usize,
        timeout: Duration,
    ) -> Result<Option<HomeBranchAudit>, Denial> {
        let (slot, _) = self
            .recorded
            .wait_timeout_while(self.state(), timeout, |state| {
                state
                    .as_ref()
                    .is_some_and(|state| state.ledger.audit_count() <= seen)
            })
            .unwrap_or_else(PoisonError::into_inner);
        let state = slot.as_ref().ok_or(Denial::OwnerUnavailable)?;
        let (prefix, _, tail) = state.ledger.audit_tail();
        let at = seen.checked_sub(prefix).ok_or(Denial::Malformed)?;
        Ok(tail.get(at).cloned())
    }
}
