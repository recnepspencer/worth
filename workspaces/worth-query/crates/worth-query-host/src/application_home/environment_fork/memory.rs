//! The fork catalog of a Memory Home, which pins its committed versions.

use std::sync::Arc;

use worth_foundational::facade::{HomeIdentity, HomeIncarnation};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_home_integration::install_home_environments,
    application_installation::WorthQueryProgramApplicationRuntime, product::WorthQueryCommitPulse,
};
use worth_runtime_world::facade::{HomeFrontierComponents, HomeRootManifest, PhysicalRootPointer};
use worth_store_application::{HomeForkCatalog, VolatileHomeRetention};

use super::EnvironmentForks;

impl EnvironmentForks {
    /// The forks of a Memory Home, governing its branches from here on.
    pub(crate) fn of_memory<S: ApplicationSchema, P>(
        query: &WorthQueryProgramApplicationRuntime<S, P>,
    ) -> Arc<Self> {
        let graph = query.runtime();
        let pulse: WorthQueryCommitPulse = graph.commit_pulse();
        let retention = VolatileHomeRetention::new(move || frontier(pulse.version()));
        let home = HomeIdentity::from_observed_bytes([0x4D; 16]).expect("a nonzero identity");
        let forks = Self::new(Arc::new(HomeForkCatalog::memory(home, retention)));
        install_home_environments(graph, Arc::clone(&forks) as _);
        forks
    }
}

/// A Memory Home has no physical roots. Its frontier is the committed version,
/// which is all a volatile pin protects.
fn frontier(version: u64) -> HomeRootManifest {
    let root = |component| PhysicalRootPointer::from_retention_owner(version, component);
    HomeRootManifest::seal(
        HomeIncarnation::initial(),
        version,
        HomeFrontierComponents {
            native_root: root(1),
            world_root: root(2),
            signal_root: root(3),
            product_map_root: root(4),
        },
        [0; 32],
    )
}
