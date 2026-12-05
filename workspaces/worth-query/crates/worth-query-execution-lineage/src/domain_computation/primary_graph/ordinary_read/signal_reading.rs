//! Typed providers and the persistence contact for installed Signal readings.
use super::super::{WorthQueryManagedComputationCheckpoint, WorthQueryManagedComputationDenial};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::ProductBranchObservation;
use worth_signal::facade::durability::{
    DisclosureScopeKey, OverlayEntryKey, SchemaVersionDigest, SignalOverlayPage,
    SignalReadingOverlay,
};

pub use worth_signal::facade::durability::{SignalReadingInputs, SignalReadingTopology};

/// Authored encoding and computation of the nodes of an installed reading.
pub trait WorthQuerySignalReadingEvaluator {
    type Observation;
    type Value;
    type Stopped;

    /// Encode the authorized data consumed by this source node.
    fn source(&self, observation: &Self::Observation, node: usize) -> Vec<u8>;

    /// Compute from the node's declared inputs. Equal output bytes suppress
    /// downstream recomputation.
    fn compute_node(
        &self,
        node: usize,
        inputs: SignalReadingInputs<'_>,
        checkpoint: &mut WorthQueryManagedComputationCheckpoint<'_>,
    ) -> Result<Vec<u8>, WorthQueryManagedComputationDenial<Self::Stopped>>;

    fn decode_root(&self, bytes: &[u8]) -> Option<Self::Value>;
}

/// The exact scope and selected branch authorizing access to a derived page.
pub struct WorthQuerySignalReadingPage {
    pub(super) branch: ProductBranchObservation,
    pub(super) program: Option<worth_proof::AdmittedBranchProgramSource>,
    pub(super) scope: DisclosureScopeKey,
    pub(super) schema: SchemaVersionDigest,
    pub(super) slot: u32,
}

impl WorthQuerySignalReadingPage {
    pub fn branch(&self) -> &ProductBranchObservation {
        &self.branch
    }

    pub fn program(&self) -> Option<&worth_proof::AdmittedBranchProgramSource> {
        self.program.as_ref()
    }

    pub const fn scope(&self) -> DisclosureScopeKey {
        self.scope
    }

    pub const fn schema(&self) -> SchemaVersionDigest {
        self.schema
    }

    pub const fn slot(&self) -> u32 {
        self.slot
    }
}

/// Optional cache for the admitted reading. A miss uses the authorized source.
pub trait WorthQuerySignalReadingCache {
    fn inspect(
        &self,
        page: &WorthQuerySignalReadingPage,
        execution: &ExecutionRequest<'_, '_>,
        inspect: &mut dyn FnMut(SignalOverlayPage<'_>),
    );

    fn persist(
        &self,
        page: &WorthQuerySignalReadingPage,
        execution: &ExecutionRequest<'_, '_>,
        entries: &[(OverlayEntryKey, &[u8])],
    );
}

pub struct WorthQuerySignalReadingRequest<'a> {
    pub cache: &'a dyn WorthQuerySignalReadingCache,
    pub reuse: WorthQuerySignalReadingReuse<'a>,
}

#[derive(Clone, Copy)]
pub enum WorthQuerySignalReadingReuse<'a> {
    Standalone,
    Previous(&'a WorthQuerySignalReadingArtifacts),
    Target(&'a WorthQuerySignalReadingArtifacts),
}

impl WorthQuerySignalReadingReuse<'_> {
    pub(super) fn overlay(&self) -> Option<&SignalReadingOverlay> {
        match self {
            Self::Standalone => None,
            Self::Previous(artifacts) | Self::Target(artifacts) => Some(&artifacts.overlay),
        }
    }
}

pub struct WorthQuerySignalReadingArtifacts {
    pub overlay: SignalReadingOverlay,
    pub(super) _memory: Option<worth_execution::ExecutionMemoryReservation>,
}

pub struct WorthQuerySignalReadingAnswer<T> {
    pub value: Arc<T>,
    pub artifacts: Arc<WorthQuerySignalReadingArtifacts>,
}

pub enum WorthQueryInstalledReadingAnswer<T> {
    Plain(Arc<T>),
    Signal(WorthQuerySignalReadingAnswer<T>),
}

impl<T> WorthQueryInstalledReadingAnswer<T> {
    pub fn into_value(self) -> Arc<T> {
        match self {
            Self::Plain(value) => value,
            Self::Signal(answer) => answer.value,
        }
    }
}
