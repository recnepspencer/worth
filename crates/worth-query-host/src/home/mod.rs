//! One open home of program `P`: pure userland runtime handle.
//!
//! Setup (`HomeBuilder`), recovery (`IsolatedHome`), and operator/maintenance/
//! worker/replica capabilities (`OpsHome`, `HomeWorker`) live in
//! `worth-query-open` and `worth-query-ops` over `worth-query-runtime`.

mod enumeration;
mod face;
mod govern;
mod preconditions;
mod readiness;

use std::marker::PhantomData;
use std::sync::{Arc, OnceLock};

use worth_query_decl::lowering::{ProgramScope, ProjectResources};
use worth_query_decl::{ProgramDecl, WorthProgram};
use worth_value::Timestamp;

pub use govern::{GovernanceTx, Role};
pub use preconditions::Precondition;
pub use readiness::{ApprovalProposal, ApprovalReadiness};

// Internal runtime re-exports for sibling modules inside `worth-query-host`.
pub(crate) use worth_query_runtime::{
    again, corrupt, discloses_alike, durable_layout, ends_request, head_decides, passing,
    program_space, read_keyed, read_part, scan_keyed_filtered, write_expiring_keyed, write_keyed,
    Asks, BoundPart, Call, Core, DisclosureFingerprint, Evidence, Fenced, KeyedScan, Mark, Pinned,
    Question, Recipe, Recipes, ScheduleRegistry, Standing,
};

use crate::Error;

pub(crate) type ResourceRebuilder<P> =
    Arc<dyn Fn(&Home<P>) -> Result<<P as ProgramScope>::Resources, Error> + Send + Sync>;

/// One open home of program `P`. Cheap to clone; every clone shares the
/// same store, root and holders.
pub struct Home<P: ProgramScope> {
    pub(crate) core: Arc<Core>,
    pub(crate) schedules: Arc<ScheduleRegistry>,
    pub(crate) resources: Arc<OnceLock<P::Resources>>,
    pub(crate) rebuilder: Arc<OnceLock<ResourceRebuilder<P>>>,
    program: PhantomData<fn(P) -> P>,
}

impl<P: ProgramScope> Clone for Home<P> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            core: self.core.clone(),
            schedules: self.schedules.clone(),
            resources: self.resources.clone(),
            rebuilder: self.rebuilder.clone(),
            program: PhantomData,
        }
    }
}

impl<P: ProgramScope> Home<P> {
    #[inline]
    pub(crate) fn from_core(
        core: Arc<Core>,
        schedules: Arc<ScheduleRegistry>,
        resources: Arc<OnceLock<P::Resources>>,
    ) -> Self {
        Self {
            core,
            schedules,
            resources,
            rebuilder: Arc::new(OnceLock::new()),
            program: PhantomData,
        }
    }

    /// Use the same open home through a declared part.
    #[inline]
    pub fn part<M>(&self) -> Home<M>
    where
        P: worth_query_decl::lowering::Contains<M>,
        M: worth_query_decl::lowering::WorthPart + ProjectResources<P>,
    {
        let projected = Arc::new(OnceLock::new());
        if let Some(res) = self.resources.get() {
            projected.get_or_init(|| M::project_resources(res));
        }
        Home::from_core(self.core.clone(), self.schedules.clone(), projected)
    }

    /// The home's clock now: the instant grant windows, live cutoffs and
    /// commit records are decided against.
    #[inline]
    pub fn clock(&self) -> Result<Timestamp, Error> {
        self.core.now()
    }

    /// The id this home was opened under. A fork or restored child has another.
    #[inline]
    pub fn home_id(&self) -> worth_id::HomeId {
        self.core.rel.home_id()
    }

    /// The checked program this home runs.
    #[inline]
    pub fn program(&self) -> &ProgramDecl {
        &self.core.program
    }

    /// Closes the home cleanly once no holder remains live.
    #[inline]
    pub fn close(&self) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        Ok(self.core.rel.close()?)
    }
}
