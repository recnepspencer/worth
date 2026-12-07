//! The Home's derived cross-branch reachability journal.
//!
//! Entries commit in the same WAL member as the head move they describe. The
//! cache they record is rebuilt from heads on open; the retained entries are
//! read back so the installing owner can check them against that rebuild.
use crate::registry::GLOBAL_REACHABILITY_JOURNAL;
use worth_store::physical_runtime::OrderedJournalReadFailure;
use worth_store_ordered_journal::facade::OrderedJournalName;

/// Why the retained reachability entries could not be read.
#[derive(Debug)]
pub enum GlobalReachabilityReadDenial {
    JournalUnavailable,
    Read(OrderedJournalReadFailure),
}

/// The largest single reachability entry a reopen reads back.
const MAXIMUM_ENTRY_BYTES: u64 = 1 << 20;

impl crate::ReadmittedApplicationHome {
    /// Retained reachability entries, oldest first. Entries a checkpoint
    /// acknowledged may already be reclaimed; the retained suffix is returned.
    pub fn global_reachability_entries(
        &self,
    ) -> Result<Vec<Vec<u8>>, GlobalReachabilityReadDenial> {
        use GlobalReachabilityReadDenial as Denial;
        let name =
            OrderedJournalName::new(GLOBAL_REACHABILITY_JOURNAL).expect("closed Home journal");
        let journal = self
            .context
            .serving
            .ordered_journal(name)
            .map_err(|_| Denial::JournalUnavailable)?;
        let Some(head) = journal.head().map_err(Denial::Read)? else {
            return Ok(Vec::new());
        };
        let mut entries = Vec::new();
        for position in (1..=head.position()).rev() {
            match journal.read(position, MAXIMUM_ENTRY_BYTES) {
                Ok(payload) => entries.push(payload.into_bytes()),
                // A damaged, oversized or unfunded entry is never a reclaimed one.
                Err(
                    failure @ (OrderedJournalReadFailure::Damaged
                    | OrderedJournalReadFailure::LimitExceeded { .. }
                    | OrderedJournalReadFailure::Execution(_)),
                ) => return Err(Denial::Read(failure)),
                // Below the retained suffix: acknowledged entries were reclaimed.
                Err(_) if !entries.is_empty() || position < head.position() => break,
                Err(failure) => return Err(Denial::Read(failure)),
            }
        }
        entries.reverse();
        Ok(entries)
    }
}
