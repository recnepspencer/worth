//! Memory Home frontier pins: Store's volatile pin table over a frontier that
//! advances with the Home's committed publications, so pin custody follows the
//! same `Active -> Expiring -> Expired` law as a Directory Home.
use std::sync::{Arc, OnceLock};

use worth_foundational::facade::HomeIncarnation;
use worth_query_execution::facade::product::WorthQueryCommitPulse;
use worth_runtime_world::facade::{
    HomeFrontierComponents, HomeRootManifest, PhysicalRootPointer, RuntimeWorldRetentionPort,
};
use worth_store_application::facade::VolatileHomeRetention;

/// The retention owner and the late-bound pulse its frontier reads once the
/// Memory Home has installed its product root.
pub(super) struct MemoryFrontierRetention {
    pulse: Arc<OnceLock<WorthQueryCommitPulse>>,
    retention: Arc<VolatileHomeRetention>,
}

impl MemoryFrontierRetention {
    pub(super) fn new() -> Self {
        let pulse = Arc::new(OnceLock::<WorthQueryCommitPulse>::new());
        let source = Arc::clone(&pulse);
        let retention = VolatileHomeRetention::new(move || {
            memory_frontier(source.get().map_or(0, WorthQueryCommitPulse::version))
        });
        Self {
            pulse,
            retention: Arc::new(retention),
        }
    }

    pub(super) fn port(&self) -> Arc<dyn RuntimeWorldRetentionPort> {
        self.retention.clone()
    }

    pub(super) fn volatile(&self) -> VolatileHomeRetention {
        self.retention.as_ref().clone()
    }

    /// Bind the frontier to the opened Home's committed publications.
    pub(super) fn bind(&self, pulse: WorthQueryCommitPulse) {
        let _ = self.pulse.set(pulse);
    }
}

/// A Memory Home has no physical roots; its sealed frontier names the committed
/// publication version, which is all a volatile pin protects.
fn memory_frontier(sequence: u64) -> HomeRootManifest {
    let root = |position| PhysicalRootPointer::from_retention_owner(sequence, position);
    HomeRootManifest::seal(
        HomeIncarnation::initial(),
        sequence,
        HomeFrontierComponents {
            native_root: root(1),
            world_root: root(2),
            signal_root: root(3),
            product_map_root: root(4),
        },
        [0; 32],
    )
}
