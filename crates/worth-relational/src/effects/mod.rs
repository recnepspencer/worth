//! The home effect ledger: effects enqueued atomically with the commit that
//! asks for them, claimed under an incarnation fence, sent through an
//! [`EffectDriver`], and settled, reconciled or cancelled as home rows.

mod driver;
mod inbound;
mod posture;
mod record;
mod transition;

pub use driver::EffectDriver;
pub(crate) use inbound::{check_pin, report};
pub use inbound::{EffectPin, Inbound, ReconcileOutcome};
pub(crate) use posture::posture_key;
pub use posture::EffectPosture;
pub(crate) use record::effect_key;
pub use record::{
    EffectIntent, EffectPayload, EffectRecord, EffectState, IdempotencyKey, AUDIT_DESTINATION,
};
pub(crate) use transition::{cancel, claim, inherit, reconcile, reinstate, settle};
pub use transition::{DriverOutcome, EffectClaim};

use crate::rows::{RowKey, Scope, SystemCluster};

/// Every ledger row.
pub(crate) fn ledger_range() -> std::ops::RangeInclusive<RowKey> {
    RowKey::cluster_range(Scope::Home, SystemCluster::Effects.id())
}
