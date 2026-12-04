//! Bind durable dependency capture to the evidence's exact snapshot.
use super::durable_dependencies::currentness::RelationalAuthorizationDependencySnapshots;
use super::{
    durable_dependencies::capture::capture, RelationalAuthorizationDependencyDenial as Denial,
    RelationalAuthorizationDurableDependencies, RelationalAuthorizationObservationEvidence,
};
use crate::runtime::RelationalRuntime;

impl RelationalRuntime {
    /// Capture exact source revisions from the evidence's own immutable root.
    /// Cost is O(tracked reads); no graph reconstruction is permitted here.
    pub fn capture_authorization_durable_dependencies(
        &self,
        evidence: &RelationalAuthorizationObservationEvidence,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<RelationalAuthorizationDurableDependencies, Denial> {
        let (view, _) =
            <RelationalAuthorizationDependencySnapshots as From<&RelationalRuntime>>::from(self)
                .project(evidence.snapshot())?;
        let mut indexes: Vec<_> = evidence
            .paths()
            .iter()
            .flat_map(|path| path.reachability_reads().iter().map(reachability_index))
            .collect();
        indexes.sort_unstable();
        indexes.dedup();
        let closures = if indexes.is_empty() {
            super::RelationalAuthorizationReachabilityIndexes::default()
        } else {
            use worth_relational_mutation::internal_port::authorization::reachability_index::RelationalAuthorizationReachabilitySelection as _;
            self.select_reachability_indexes(evidence.snapshot(), &indexes, execution)?
        };
        capture(&view, &closures, execution, evidence)
    }
}

fn reachability_index(
    read: &super::RelationalAuthorizationReachabilityDependency,
) -> crate::indexes::data::DerivedIndexId {
    use super::RelationalAuthorizationReachabilityDependency as Read;
    match read {
        Read::Range { index, .. } | Read::Pair { index, .. } => *index,
    }
}

impl<'a> From<&'a RelationalRuntime> for RelationalAuthorizationDependencySnapshots<'a> {
    fn from(runtime: &'a RelationalRuntime) -> Self {
        Self {
            projection: runtime.into(),
            directory: runtime.into(),
            closures: runtime,
        }
    }
}
impl<'a> From<&'a mut RelationalRuntime> for RelationalAuthorizationDependencySnapshots<'a> {
    fn from(runtime: &'a mut RelationalRuntime) -> Self {
        (&*runtime).into()
    }
}
impl<'a> From<&'a Box<RelationalRuntime>> for RelationalAuthorizationDependencySnapshots<'a> {
    fn from(runtime: &'a Box<RelationalRuntime>) -> Self {
        runtime.as_ref().into()
    }
}
