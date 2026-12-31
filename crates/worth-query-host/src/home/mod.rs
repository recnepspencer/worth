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
use std::sync::Arc;

use worth_query_decl::{ProgramDecl, WorthProgram};
use worth_value::Timestamp;

pub use govern::GovernanceTx;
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

/// One open home of program `P`. Cheap to clone; every clone shares the
/// same store, root and holders.
pub struct Home<P> {
    pub(crate) core: Arc<Core>,
    pub(crate) schedules: Arc<ScheduleRegistry>,
    program: PhantomData<fn(P) -> P>,
}

impl<P> Clone for Home<P> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            core: self.core.clone(),
            schedules: self.schedules.clone(),
            program: PhantomData,
        }
    }
}

impl<P> Home<P> {
    #[inline]
    pub(crate) fn from_core(core: Arc<Core>, schedules: Arc<ScheduleRegistry>) -> Self {
        Self {
            core,
            schedules,
            program: PhantomData,
        }
    }

    /// Use the same open home through a declared part.
    #[inline]
    pub fn part<M: worth_query_decl::lowering::WorthPart>(&self) -> Home<M>
    where
        P: worth_query_decl::lowering::Contains<M>,
    {
        Home::from_core(self.core.clone(), self.schedules.clone())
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
