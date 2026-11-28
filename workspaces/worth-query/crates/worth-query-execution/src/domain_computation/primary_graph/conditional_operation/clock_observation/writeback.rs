//! Conditional writeback sources are issued by completed computations.
use worth_runtime_bridge::facade::BridgeConditionalWritebackSource;

/// A computed source retained from the canonical product's clock observation.
#[derive(Clone, Debug)]
pub struct WorthQueryConditionalWritebackSource(BridgeConditionalWritebackSource);

impl WorthQueryConditionalWritebackSource {
    pub(in crate::domain_computation::primary_graph::conditional_operation) fn from_decision(
        source: BridgeConditionalWritebackSource,
    ) -> Self {
        Self(source)
    }

    pub(crate) fn bridge_source(&self) -> &BridgeConditionalWritebackSource {
        &self.0
    }
}

pub(in crate::domain_computation::primary_graph::conditional_operation) type ConditionalWritebackSources =
    Vec<WorthQueryConditionalWritebackSource>;

impl<Clock> super::WorthQueryConditionalClockObservationReceipt<Clock> {
    /// Exact computed sources from this accepted clock observation.
    pub fn writeback_sources(&self) -> &[WorthQueryConditionalWritebackSource] {
        &self.writeback_sources
    }
}

impl<Schema: worth_query_installation::facade::ApplicationSchema, Node, Clock>
    super::WorthQueryConditionalClockObservationPort<'_, Schema, Node, Clock>
{
    pub(super) fn settle_writeback_sources(&self, outcome: &mut super::ErasedClockObservationOutcome, retain: bool) {
        use super::ErasedClockObservationOutcome as Outcome;
        use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
        let (Outcome::Accepted(receipt) | Outcome::Duplicate(receipt)) = outcome else {
            return;
        };
        let product = self.truth.product();
        if !retain || product.product_branch() != self.runtime.current_world() {
            receipt.writeback_sources.clear();
            return;
        }
        if !receipt.writeback_sources.is_empty() {
            let lease = product.bridge_source();
            receipt.writeback_sources.retain_mut(|source| source.0.retain_source(&lease));
        }
    }
}
