use super::{ExecutionRequest, RequestBacking};
use crate::{ReadWorkKind, WorkLedgerEvent, WorkLedgerSink};

impl<'request> ExecutionRequest<'request, '_> {
    /// Record one source visit when this call has a ledger.
    #[inline]
    pub fn record_read_work(self, kind: ReadWorkKind) {
        if let Some(ledger) = self.work_ledger() {
            ledger.record_read_work(kind);
        }
    }

    /// The host call's ledger, when it asked for one.
    pub fn work_ledger(self) -> Option<&'request WorkLedgerSink> {
        match self.form {
            RequestBacking::Leased(lease) => lease.work_ledger(),
            RequestBacking::Serial(_) => None,
        }
    }

    /// Counts one event when the host call asked for a ledger.
    ///
    /// Complexity: O(1) without a ledger, O(log identities) with one.
    pub fn record_work(self, event: WorkLedgerEvent, identity: &str) {
        if let Some(ledger) = self.work_ledger() {
            ledger.record(event, identity);
        }
    }

    /// Counts `amount` occurrences of one event when the host call asked for
    /// a ledger.
    ///
    /// Complexity: O(1) without a ledger, O(log identities) with one.
    pub fn record_work_many(self, event: WorkLedgerEvent, identity: &str, amount: u64) {
        if let Some(ledger) = self.work_ledger() {
            ledger.record_many(event, identity, amount);
        }
    }
}
