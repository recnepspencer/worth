//! The seam an environment implements to send effects.

use super::record::{EffectIntent, IdempotencyKey};
use super::transition::DriverOutcome;

/// Sends effects to their providers. `dispatch` is called only after the
/// claim it runs under is power-loss durable; `reconcile` asks the provider
/// what became of an effect by its stable idempotency key.
pub trait EffectDriver {
    fn dispatch(&self, key: &IdempotencyKey, intent: &EffectIntent) -> DriverOutcome;

    fn reconcile(&self, key: &IdempotencyKey) -> DriverOutcome;
}
