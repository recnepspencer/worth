//! The fork catalog of a Memory Home, which pins its committed versions.

use std::sync::Arc;

use crate::application_home::{HomeBranchCustody, HomeForkCatalog};
use worth_foundational::facade::HomeIdentity;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_home_integration::install_home_environments,
    application_installation::WorthQueryProgramApplicationRuntime,
};
use worth_store_application::VolatileHomeRetention;

use super::EnvironmentForks;

impl EnvironmentForks {
    /// The forks of a Memory Home, governing its branches from here on.
    pub(crate) fn of_memory<S: ApplicationSchema, P>(
        query: &WorthQueryProgramApplicationRuntime<S, P>,
        retention: VolatileHomeRetention,
    ) -> Arc<Self> {
        let graph = query.runtime();
        let home = HomeIdentity::from_observed_bytes([0x4D; 16]).expect("a nonzero identity");
        let forks = Self::new(
            Arc::new(HomeForkCatalog::memory(home, retention.clone())),
            Arc::new(HomeBranchCustody::memory(home, retention)),
        );
        assert!(install_home_environments(graph, Arc::clone(&forks) as _));
        forks
    }
}
