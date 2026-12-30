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
use worth_id::BranchId;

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

/// Retire custody without rewriting the provider operation or its scheduling facts.
pub(crate) fn release_inputs(
    fields: &crate::rows::StoredCell,
) -> Result<Option<crate::rows::StoredCell>, Error> {
    let mut record = record::decode_effect(fields)?;
    if record.released || record.intent().payload.inputs().is_empty() {
        return Ok(None);
    }
    record.released = true;
    Ok(Some(record.cell()))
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

/// Read immutable source bindings even after transport custody is released.
pub(crate) fn question_inputs(
    rows: &RowSpace,
    effect: u64,
    origin: BranchId,
    kind: (u64, u64),
) -> Result<Vec<crate::EffectInput>, Error> {
    let row = rows
        .get(&effect_key(effect))?
        .ok_or(Error::EffectClosed { effect })?;
    let record = record::decode_effect(row.cell())?;
    let intent = record.intent();
    if record.origin() != origin
        || record.state().cancelled()
        || (intent.destination, intent.operation) != kind
    {
        return Err(Error::EffectClosed { effect });
    }
    Ok(intent.payload.inputs().to_vec())
}

pub fn ledger_range() -> std::ops::RangeInclusive<RowKey> {
    effect_key(0)..=effect_key(u64::MAX)
}

impl record::EffectRecord {
    /// The ledger cell staged by commit splice.
    pub(crate) fn cell(&self) -> crate::rows::StoredCell {
        record::encode_effect(self)
    }
}
