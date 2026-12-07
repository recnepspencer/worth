//! Install bounded live input slots alongside a programme's reading topology.
use std::num::NonZeroUsize;

use worth_signal::facade::{durability::InstalledSignalObservedChannel, TemporalDuration};

use super::BridgeConditionalRuntimeBuilder;

impl BridgeConditionalRuntimeBuilder {
    pub fn install_observed_channel(
        &mut self,
        max_entries: NonZeroUsize,
        stale_after: TemporalDuration,
    ) -> InstalledSignalObservedChannel {
        InstalledSignalObservedChannel::install(
            &mut self.runtime.signal_runtime_mut().graph_mut(),
            max_entries,
            stale_after,
        )
    }
}
