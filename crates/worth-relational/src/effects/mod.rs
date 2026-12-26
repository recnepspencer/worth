//! The home effect ledger: effects enqueued atomically with the commit that
//! asks for them, claimed under an incarnation fence, sent through an
//! `worth_home::EffectDriver`, and settled, reconciled or cancelled as home rows.

mod inbound;
pub(crate) mod record;
mod retry;
mod transition;

use crate::rows::{held, LoggedWrite, RowKey, RowSpace};
use crate::Error;
pub use inbound::report;
pub use inbound::{Inbound, ReconcileOutcome};
pub use record::effect_key;
pub use record::{EffectIntent, EffectPayload, EffectState, IdempotencyKey, AUDIT_DESTINATION};
pub use retry::deadline;
pub use retry::EffectRetry;
pub use transition::{cancel, inherit, reinstate};
pub use transition::{
    reserve_effect, revise_effect, schedule_effect, DriverOutcome, EffectRevision, EffectSchedule,
};
use worth_id::{BranchId, HomeIncarnation};

/// Retire only unsent evidence owned by the discarded reference. The
/// ledger row and its payload stay under normal custody.
pub(crate) fn dispose(
    home: &RowSpace,
    branch: BranchId,
    writes: &mut Vec<LoggedWrite>,
) -> Result<(), Error> {
    home.scan_while(&held(branch).items_range(), |marker, _| {
        let key = effect_key(marker.item().slot());
        let row = home
            .get(&key)?
            .ok_or(Error::Corrupt("missing held effect"))?;
        let record = record::decode_effect(row.cell())?;
        if record.origin != branch || record.state != EffectState::Pending || record.dispatchable {
            return Err(Error::Corrupt("held effect owner"));
        }
        writes.push(LoggedWrite::authored(
            key,
            Some(record::encode_effect(&cancel(record)?)),
        ));
        Ok(true)
    })?;
    writes.sort_by_key(|w| w.key);
    Ok(())
}

/// The standing of an effect on its issuing branch, without its payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EffectStanding {
    Live,
    Settled,
    Parked,
    Withdrawn,
}

pub(crate) fn standing(
    fields: &crate::rows::StoredCell,
    origin: BranchId,
) -> Result<(EffectStanding, u64), Error> {
    let row = record::decode_effect(fields)?;
    Ok((
        if row.origin != origin || row.state.cancelled() {
            EffectStanding::Withdrawn
        } else if row.progress.disposition.parked() {
            EffectStanding::Parked
        } else if row.state.is_terminal() {
            EffectStanding::Settled
        } else {
            EffectStanding::Live
        },
        row.generation(),
    ))
}

pub fn ledger_range() -> std::ops::RangeInclusive<RowKey> {
    effect_key(0)..=effect_key(u64::MAX)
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
    pub(crate) fn cell(self) -> crate::rows::StoredCell {
        record::encode_effect(&record::EffectRecord {
            id: self.id,
            intent: self.intent,
            origin: self.origin,
            origin_clock: self.origin_clock,
            origin_incarnation: self.origin_incarnation,
            state: self.state,
            claims: self.claims,
            dispatchable: self.dispatchable,
            progress: crate::rows::EffectProgress::default(),
        })
    }
}
