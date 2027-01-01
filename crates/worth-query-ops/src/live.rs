//! Live-query telemetry extensions.
use worth_query_decl::lowering::{FieldType, PageSpec};
pub use worth_query_host::{Changes, LiveFold, LiveSettled, SettledDelta, SettledPage};
use worth_query_host::{LiveGroup, LivePage};
use worth_query_runtime::{LiveId, LiveStats, RuntimeLive, RuntimeLiveGroup};

/// Telemetry and identifier extensions on [`LivePage`].
// v2-guard: law-trait
pub trait OpsLiveExt {
    fn stats(&self) -> LiveStats;
    fn id(&self) -> LiveId;
}

impl<P, Q: PageSpec> OpsLiveExt for LivePage<P, Q> {
    fn stats(&self) -> LiveStats {
        self.runtime_stats()
    }
    fn id(&self) -> LiveId {
        self.runtime_id()
    }
}

/// Telemetry extension on [`LiveGroup`].
// v2-guard: law-trait
pub trait OpsLiveGroupExt {
    fn stats(&self) -> LiveStats;
    fn id(&self) -> LiveId;
}

impl<P, Q: PageSpec, K: FieldType + Ord> OpsLiveGroupExt for LiveGroup<P, Q, K> {
    fn stats(&self) -> LiveStats {
        self.runtime_stats()
    }
    fn id(&self) -> LiveId {
        self.runtime_id()
    }
}
