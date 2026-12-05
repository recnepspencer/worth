//! Transfers a co-committed frontier into the existing Home lease.
use super::*;
use worth_runtime_world::facade::PinScope;

const MUTATION_SNAPSHOT_SCOPE: PinScope = PinScope::new(0x736e_6170_7368_6f74);

impl DurableHomeRetention {
    /// Require the next canonical mutation's exact successor frontier in the
    /// member that publishes the mutation and its World occurrence.
    /// Preserve the application result even if observing the pin must recover.
    pub fn with_required_mutation_pin<T>(
        &self,
        publish: impl FnOnce() -> T,
    ) -> Result<(T, Result<Option<PinnedFrontierLease>, RetentionPortDenial>), RetentionPortDenial>
    {
        let pins = self.pins()?;
        let owner = payload::encode(
            self.inner.incarnation,
            self.inner.program_digest,
            MUTATION_SNAPSHOT_SCOPE,
        );
        let (result, receipt) = pins
            .with_required_successor(
                RootPinDropPolicy::RetainUntilChildrenDrain,
                owner.into(),
                publish,
            )
            .map_err(denial)?;
        Ok((
            result,
            receipt
                .map(|receipt| self.lease_from_receipt(&pins, receipt))
                .transpose(),
        ))
    }
}
