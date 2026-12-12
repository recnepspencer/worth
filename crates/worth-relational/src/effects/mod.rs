//! The home effect ledger: effects enqueued atomically with the commit that
//! asks for them, claimed under an incarnation fence, sent through an
//! [`crate::EffectDriver`], and settled, reconciled or cancelled as home rows.

mod inbound;
pub(crate) mod record;
mod retry;
mod transition;

pub(crate) use inbound::{check_pin, report};
pub use inbound::{EffectPin, Inbound, ReconcileOutcome};
pub(crate) use record::effect_key;
pub use record::{EffectIntent, EffectPayload, EffectState, IdempotencyKey, AUDIT_DESTINATION};
pub(crate) use retry::deadline;
pub use retry::EffectRetry;
pub use transition::DriverOutcome;
pub(crate) use transition::{cancel, inherit, reinstate};
use worth_id::{BranchId, HomeIncarnation};

use crate::rows::{RowKey, Scope, SystemCluster};

/// Retire only unsent evidence owned by the discarded reference. The
/// ledger row and its payload stay under normal custody.
pub(crate) fn dispose(
    home: &crate::rows::RowSpace,
    branch: worth_id::BranchId,
    writes: &mut Vec<crate::rows::LoggedWrite>,
) -> Result<(), crate::Error> {
    home.scan_while(&ledger_range(), |key, row| {
        let record = EffectRecord::decode(row.cell())?;
        if record.origin == branch && record.state == EffectState::Pending {
            writes.push(crate::rows::LoggedWrite::authored(
                *key,
                Some(cancel(record)?.cell()),
            ));
        }
        Ok(true)
    })?;
    writes.sort_by_key(|w| w.key);
    Ok(())
}

/// Every ledger row.
pub(crate) fn ledger_range() -> std::ops::RangeInclusive<RowKey> {
    RowKey::cluster_range(Scope::Home, SystemCluster::Effects.id())
}

/// Enqueue input from commit splice, before the Home row batch binds
/// the installed policy and materializes the scheduling projections.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct EffectRecord {
    pub(crate) id: u64,
    pub(crate) intent: EffectIntent,
    pub(crate) origin: BranchId,
    /// The branch clock of the commit that enqueued it.
    pub(crate) origin_clock: u64,
    /// The incarnation of the origin branch when the effect was enqueued.
    pub(crate) origin_incarnation: HomeIncarnation,
    pub(crate) state: EffectState,
    pub(crate) claims: u64,
    pub(crate) dispatchable: bool,
}

impl EffectRecord {
    pub(crate) fn cell(self) -> crate::rows::Cell {
        record::EffectRecord {
            id: self.id,
            intent: self.intent,
            origin: self.origin,
            origin_clock: self.origin_clock,
            origin_incarnation: self.origin_incarnation,
            state: self.state,
            claims: self.claims,
            dispatchable: self.dispatchable,
            progress: crate::rows::EffectProgress::default(),
        }
        .cell()
    }
}
