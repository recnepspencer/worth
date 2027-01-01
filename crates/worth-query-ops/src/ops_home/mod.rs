//! `OpsHome<'a, P>`: operator facade borrowing the same open runtime `Core`
//! as a `worth_query_host::Home<P>`.

mod branches;
mod effects;
mod reconcile;
mod schedule;
mod storage;

use std::sync::{Arc, OnceLock};

use worth_home::HomeRecords;
use worth_query_decl::lowering::{Declares, ProgramScope, Record, WorthRecord};
use worth_query_decl::WorthProgram;
use worth_query_host::{Error, Home, Session};
use worth_query_runtime::{
    Core, InspectionRevision, PlatformRecordGrant, RecordWatchPoller, ReplicaSite, ReplicaSource,
    RuntimeHome, RuntimeSession, ScheduleRegistry, StandingBinding, StandingBindings,
};
use worth_value::Timestamp;

pub(crate) use storage::maintain_core;
pub use storage::{ExpiredRecordRetirement, MemoRetirement};
pub use worth_query_decl::lowering::Transition;

/// Operator facade over an open [`Home`].
pub struct OpsHome<'a, P: ProgramScope> {
    pub(crate) home: &'a Home<P>,
}

impl<'a, P: ProgramScope> OpsHome<'a, P> {
    /// Borrow the operator plane of `home`.
    #[inline]
    pub fn new(home: &'a Home<P>) -> Self {
        Self { home }
    }

    pub(crate) fn core(&self) -> &'a Arc<Core> {
        <Home<P> as RuntimeHome<P>>::runtime_core(self.home)
    }

    pub(crate) fn schedules(&self) -> &'a Arc<ScheduleRegistry> {
        <Home<P> as RuntimeHome<P>>::runtime_schedules(self.home)
    }

    pub(crate) fn resources(&self) -> &'a Arc<OnceLock<P::Resources>> {
        <Home<P> as RuntimeHome<P>>::runtime_resources(self.home)
    }

    /// The recovery epoch this open stamps under. Every reopen begins a later one.
    #[inline]
    pub fn recovery_epoch(&self) -> worth_id::RecoveryEpoch {
        self.core().rel.epoch()
    }

    /// Whether `other` is a handle on this same open of the home.
    #[inline]
    pub fn is_same_open<O: ProgramScope>(&self, other: &Home<O>) -> bool {
        Arc::ptr_eq(
            self.core(),
            <Home<O> as RuntimeHome<O>>::runtime_core(other),
        )
    }

    /// Earliest unreleased lease expiry strictly after [`Home::clock`].
    #[inline]
    pub fn next_lease_expiry(&self) -> Result<Option<Timestamp>, Error> {
        self.core().require_open()?;
        Ok(self.core().rel.next_lease_expiry()?)
    }

    /// Read the selected journal and the earliest access boundary of
    /// every branch name the inspector can display.
    #[inline]
    pub fn inspection_revision(&self, session: &Session<P>) -> Result<InspectionRevision, Error> {
        if !Arc::ptr_eq(self.core(), session.runtime_core()) {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::ForeignView,
            ));
        }
        self.core().require_open()?;
        let branch = session.runtime_branch()?;
        let view = self
            .core()
            .open_view(branch, session.runtime_reader(), None)?;
        let (catalog, until) = HomeRecords::inspection_catalog(&view.view)?;
        Ok(InspectionRevision {
            catalog,
            branch,
            head: view.view.commit(),
            access: view.posture,
            until,
        })
    }

    /// The home's diagnostic feeds, without retaining the directory writer.
    #[inline]
    pub fn diagnostics(&self) -> crate::Diagnostics {
        crate::Diagnostics::from_core(self.core())
    }

    /// Operator leave to persist memo readings on this home.
    #[inline]
    pub fn memo_writer(&self) -> crate::MemoWriter<P> {
        crate::MemoWriter::from_core(self.core())
    }

    /// The home-wide governance plane: principals, groups, grants and
    /// branch protection.
    #[inline]
    pub fn governance(&self) -> crate::Governance<'a>
    where
        P: WorthProgram,
    {
        crate::Governance::new(self.core())
    }

    /// Bind a co-hosted identity provider without keeping this home open.
    #[inline]
    pub fn standing_binding(&self) -> StandingBinding
    where
        P: WorthProgram,
    {
        StandingBinding::from_core(self.core())
    }

    /// The directories this home, as their identity provider, publishes
    /// standing to, locked.
    #[inline]
    pub fn lock_standing_bindings(&self) -> Result<StandingBindings<'a>, Error>
    where
        P: WorthProgram,
    {
        StandingBindings::lock(self.core())
    }

    /// Register the platform service with the authority of this open home.
    pub fn platform_record_grant<R: worth_query_decl::lowering::PlatformRecord>(
        &self,
    ) -> Result<PlatformRecordGrant<P>, Error>
    where
        P: Declares<Record, R>,
    {
        PlatformRecordGrant::issue::<R>(self.core())
    }

    /// Bind a read-replica source handle for `site`.
    #[inline]
    pub fn replica_source(&self, site: ReplicaSite) -> Result<ReplicaSource<'a, P>, Error>
    where
        P: WorthProgram,
    {
        ReplicaSource::from_core(self.core(), site)
    }

    /// Watch a keyed record and, when supplied, its associated delivery in the effect ledger.
    pub fn watch_record<R: WorthRecord>(
        &self,
        watcher: &Session<P>,
        key: &R::Key,
        effect: Option<u64>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<RecordWatch, Error>
    where
        P: Declares<Record, R>,
    {
        let poll = watcher.runtime_watch_record::<R>(self.core(), key, effect, Box::new(wake))?;
        Ok(RecordWatch { poll })
    }
}

/// A live watch on one durable keyed home record.
pub struct RecordWatch {
    poll: RecordWatchPoller,
}

impl RecordWatch {
    /// Whether the record or the watcher's authority may have moved since the last call.
    pub fn changed(&mut self) -> Result<bool, Error> {
        (self.poll)()
    }
}
