//! Compare independently admitted branch readings against the target's Signal
//! results, and provide the selected Home's optional page storage.
use super::{admit_branch, BranchDenial};
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;
use crate::session::{WorthQueryHostSession, WorthQueryReadDenial};
use std::marker::PhantomData;
use std::ops::Deref;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::{
    fragment::RecordSelection, ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::{
    OverlayEntryKey, SignalOverlayPage, WorthQuerySessionReading, WorthQuerySignalReadingAnswer,
    WorthQuerySignalReadingCache, WorthQuerySignalReadingPage, WorthQuerySignalReadingRequest,
    WorthQuerySignalReadingReuse,
};
use worth_query_execution::facade::product::WorthQueryProductBranch;

pub use worth_query_execution::facade::primary_graph::{
    SignalReadingInputs, SignalReadingTopology, WorthQuerySignalReadingEvaluator,
};

type Key<S, R> = <<R as WorthQuerySessionReading<S>>::Root as RecordSelection>::Value;

/// The primary key and installed reading to compare on two branches.
pub struct BranchSignalRoot<S: ApplicationSchema, R: WorthQuerySessionReading<S>> {
    key: Key<S, R>,
    reading: PhantomData<fn() -> (S, R)>,
}

impl<S: ApplicationSchema, R: WorthQuerySessionReading<S>> BranchSignalRoot<S, R> {
    pub fn new(key: Key<S, R>) -> Self {
        Self {
            key,
            reading: PhantomData,
        }
    }
}

impl<S: ApplicationSchema, R: WorthQuerySessionReading<S>> Deref for BranchSignalRoot<S, R> {
    type Target = Key<S, R>;

    fn deref(&self) -> &Self::Target {
        &self.key
    }
}

#[derive(Debug)]
pub enum BranchSignalComparisonDenial<Stopped> {
    Branch(BranchDenial),
    Reading(WorthQueryReadDenial<Stopped>),
}

worth_query_admission::query_denial_report!(
    impl [Stopped: std::fmt::Debug + Send + Sync + 'static] BranchSignalComparisonDenial<Stopped>,
    "query.host.branches.compare_signal", "The branch readings could not be compared.",
    match {
        Self::Branch(cause) => (from cause),
        Self::Reading(cause) => (from cause),
    }
);

/// The authorized values and work of deriving the branch relative to its target.
#[derive(Debug)]
pub struct BranchSignalComparison<T> {
    branch: Arc<T>,
    target: Arc<T>,
    recomputed: usize,
    shared: usize,
}

impl<T> BranchSignalComparison<T> {
    pub fn branch_value(&self) -> &T {
        &self.branch
    }

    pub fn target_value(&self) -> &T {
        &self.target
    }

    pub const fn recomputed_nodes_on_branch(&self) -> usize {
        self.recomputed
    }

    pub const fn shared_unchanged_nodes(&self) -> usize {
        self.shared
    }
}

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    pub fn compare_derived_to_target<R>(
        &self,
        branch: &WorthQueryProductBranch,
        target: &WorthQueryProductBranch,
        root: &BranchSignalRoot<P::Schema, R>,
    ) -> Result<BranchSignalComparison<R::Value>, BranchSignalComparisonDenial<R::Stopped>>
    where
        R: WorthQuerySessionReading<P::Schema, Parameters = ()>,
        R::Value: Send + Sync + 'static,
        Key<P::Schema, R>: Clone,
    {
        use BranchSignalComparisonDenial as Denial;
        admit_branch(self.session, *branch).map_err(Denial::Branch)?;
        admit_branch(self.session, *target).map_err(Denial::Branch)?;
        let target = read_signal::<P, R>(
            &self.session.for_branch(*target),
            root,
            WorthQuerySignalReadingReuse::Standalone,
        )
        .map_err(Denial::Reading)?;
        let branch = read_signal::<P, R>(
            &self.session.for_branch(*branch),
            root,
            WorthQuerySignalReadingReuse::Target(&target.artifacts),
        )
        .map_err(Denial::Reading)?;
        Ok(BranchSignalComparison {
            branch: branch.value,
            target: target.value,
            recomputed: branch.artifacts.overlay.recomputed(),
            shared: branch.artifacts.overlay.shared(),
        })
    }
}

pub(super) fn read_signal<P, R>(
    session: &WorthQueryHostSession<'_, P::Schema, P>,
    root: &Key<P::Schema, R>,
    reuse: WorthQuerySignalReadingReuse<'_>,
) -> Result<WorthQuerySignalReadingAnswer<R::Value>, WorthQueryReadDenial<R::Stopped>>
where
    P: InstallableProgram,
    R: WorthQuerySessionReading<P::Schema, Parameters = ()>,
    R::Value: Send + Sync + 'static,
    Key<P::Schema, R>: Clone,
{
    let cache = DirectoryPageCache(
        session
            .home
            .home()
            .and_then(|home| home.directory.as_deref()),
    );
    session.read_signal::<R>(
        root,
        WorthQuerySignalReadingRequest {
            cache: &cache,
            reuse,
        },
    )
}

struct DirectoryPageCache<'a>(Option<&'a super::super::super::runtime::DirectoryHome>);

impl WorthQuerySignalReadingCache for DirectoryPageCache<'_> {
    fn inspect(
        &self,
        page: &WorthQuerySignalReadingPage,
        execution: &ExecutionRequest<'_, '_>,
        inspect: &mut dyn FnMut(SignalOverlayPage<'_>),
    ) {
        if let Some(overlay) = self
            .0
            .and_then(|home| home.signal_overlay(page.branch(), page.program()?))
            && overlay.schema_version() == page.schema()
        {
            overlay.inspect(page.slot(), page.scope(), execution, |stored| {
                inspect(stored);
                Some(())
            });
        }
    }

    fn persist(
        &self,
        page: &WorthQuerySignalReadingPage,
        execution: &ExecutionRequest<'_, '_>,
        entries: &[(OverlayEntryKey, &[u8])],
    ) {
        if let Some(overlay) = self
            .0
            .and_then(|home| home.signal_overlay(page.branch(), page.program()?))
            && overlay.schema_version() == page.schema()
        {
            overlay.persist(page.slot(), page.scope(), execution, entries);
        }
    }
}
