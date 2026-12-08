//! Installing a cross-branch projection on an opened Home.
use super::home_config::WorthQueryHomeConfig;
use super::runtime::WorthQueryApplicationHome;
use std::sync::Arc;
use worth_query_declaration::facade::cross_branch_projection::WorthCrossBranchProjectionSpec;
use worth_query_declaration::facade::{
    application_program::ApplicationProgramDefinition,
    application_schema::ApplicationSchemaComposition,
};
use worth_query_execution::facade::application_contribution::WorthQueryApplicationContributionTuple;
use worth_query_execution::facade::application_home_integration::{
    home_world_ports, install_cross_branch_projection,
};
use worth_runtime_world::facade::{
    RuntimeWorldHeadMoveProvider, WorldHeadMove, WorldHeadMoveFate, WorldHeadMovePlan,
    WorldHeadMoveRefusal,
};

type Provider = Arc<dyn RuntimeWorldHeadMoveProvider>;
type ConfirmInstall = Box<dyn FnOnce()>;
use worth_query_execution::facade::application_invariants::{
    CrossBranchJournalCheck, WorthQueryCrossBranchInstallDenial, WorthQueryCrossBranchProjection,
};

/// Why a projection could not be installed on this Home. Nothing was installed.
#[derive(Debug)]
pub enum WorthQueryCrossBranchHomeDenial {
    /// The Home's journaled reachability could not be read back.
    JournalUnavailable,
    Install(WorthQueryCrossBranchInstallDenial),
}

worth_query_admission::query_denial_report!(
    WorthQueryCrossBranchHomeDenial, "query.host.cross_branch_install",
    "The cross-branch projection could not be installed on this Home.",
    match {
        Self::JournalUnavailable => (Unavailable),
        Self::Install(WorthQueryCrossBranchInstallDenial::WorldAlreadyAdmitting) => (Conflict),
        Self::Install(WorthQueryCrossBranchInstallDenial::Rebuild(_)) => (Conflict),
        Self::Install(_) => (Indeterminate),
    }
);

impl<Schema: 'static, Program> WorthQueryApplicationHome<Schema, Program> {
    /// Rebuilds `projection` from every branch head and makes it the
    /// admission of every later head move. Install it right after opening,
    /// before the Home serves requests; a second install is refused. The
    /// rebuild is authoritative; the result counts heads whose journaled
    /// branch count it superseded because a head moved while no projection
    /// was installed.
    pub fn install_cross_branch_projection<P>(
        &self,
        projection: &Arc<WorthQueryCrossBranchProjection<P>>,
    ) -> Result<CrossBranchJournalCheck, WorthQueryCrossBranchHomeDenial>
    where
        P: WorthCrossBranchProjectionSpec + Send + Sync + 'static,
    {
        self.prepare_cross_branch_projection(projection, |provider, confirm| {
            let installed = home_world_ports(self.graph_runtime())
                .branch_port()
                .install_head_move_provider(provider);
            if installed {
                confirm();
            }
            installed
        })
    }

    fn prepare_cross_branch_projection<P>(
        &self,
        projection: &Arc<WorthQueryCrossBranchProjection<P>>,
        register: impl FnOnce(Provider, ConfirmInstall) -> bool,
    ) -> Result<CrossBranchJournalCheck, WorthQueryCrossBranchHomeDenial>
    where
        P: WorthCrossBranchProjectionSpec + Send + Sync + 'static,
    {
        let journaled = match self.inner.directory.as_ref() {
            Some(directory) => directory
                .global_reachability_entries()
                .map_err(|_| WorthQueryCrossBranchHomeDenial::JournalUnavailable)?,
            None => Vec::new(),
        };
        let journaled = journaled
            .iter()
            .filter_map(|entry| worth_runtime_world::facade::reachability_entry(entry).transpose())
            .map(|entry| entry.map(<[u8]>::to_vec))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| WorthQueryCrossBranchHomeDenial::JournalUnavailable)?;
        let host = worth_execution::SerialRequest::from_memory(
            worth_execution::SerialMemoryBudget::new(None),
            worth_execution::CancellationToken::new(),
            None,
        );
        install_cross_branch_projection(
            self.graph_runtime(),
            self.inner.global.as_ref(),
            projection,
            journaled,
            &worth_execution::ExecutionRequest::serial(&host),
            register,
        )
        .map_err(WorthQueryCrossBranchHomeDenial::Install)
    }
}

type ProjectionInstaller<S, P> = Box<
    dyn FnOnce(
        &mut HomeCrossBranchProjections<'_, S, P>,
    ) -> Result<(), WorthQueryCrossBranchHomeDenial>,
>;

pub(super) struct ConfiguredProjections<S, P>(Vec<ProjectionInstaller<S, P>>);

impl<S, P> Default for ConfiguredProjections<S, P> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<S: 'static, P> ConfiguredProjections<S, P> {
    pub(super) fn install(
        self,
        home: &WorthQueryApplicationHome<S, P>,
    ) -> Result<(), WorthQueryCrossBranchHomeDenial> {
        let mut pending = HomeCrossBranchProjections {
            home,
            providers: Vec::new(),
            confirmations: Vec::new(),
        };
        for install in self.0 {
            install(&mut pending)?;
        }
        pending.finish()
    }
}

impl<S, Program> WorthQueryHomeConfig<'_, S, Program>
where
    S: ApplicationSchemaComposition,
    Program: ApplicationProgramDefinition<S>,
    Program::Contributions: WorthQueryApplicationContributionTuple<S>,
{
    /// Rebuilds and installs a projection before the Home starts serving.
    /// Use the same projection in the program's configured commit invariant.
    pub fn with_cross_branch_projection<P>(
        mut self,
        projection: &Arc<WorthQueryCrossBranchProjection<P>>,
    ) -> Self
    where
        P: WorthCrossBranchProjectionSpec + Send + Sync + 'static,
    {
        let projection = Arc::clone(projection);
        self.cross_branch
            .0
            .push(Box::new(move |pending| pending.install(&projection)));
        self
    }
}

struct HomeCrossBranchProjections<'a, S, P> {
    home: &'a WorthQueryApplicationHome<S, P>,
    providers: Vec<Provider>,
    confirmations: Vec<ConfirmInstall>,
}

impl<S: 'static, P> HomeCrossBranchProjections<'_, S, P> {
    fn install<Projection>(
        &mut self,
        projection: &Arc<WorthQueryCrossBranchProjection<Projection>>,
    ) -> Result<(), WorthQueryCrossBranchHomeDenial>
    where
        Projection: WorthCrossBranchProjectionSpec + Send + Sync + 'static,
    {
        self.home
            .prepare_cross_branch_projection(projection, |provider, confirm| {
                self.providers.push(provider);
                self.confirmations.push(confirm);
                true
            })?;
        Ok(())
    }

    fn finish(self) -> Result<(), WorthQueryCrossBranchHomeDenial> {
        if self.providers.is_empty() {
            return Ok(());
        }
        let installed = home_world_ports(self.home.graph_runtime())
            .branch_port()
            .install_head_move_provider(Arc::new(DeclaredProjections(self.providers)));
        if !installed {
            return Err(WorthQueryCrossBranchHomeDenial::Install(
                WorthQueryCrossBranchInstallDenial::WorldAlreadyAdmitting,
            ));
        }
        for confirm in self.confirmations {
            confirm();
        }
        Ok(())
    }
}

#[derive(Debug)]
struct DeclaredProjections(Vec<Provider>);

impl RuntimeWorldHeadMoveProvider for DeclaredProjections {
    fn admit(
        &self,
        movement: &WorldHeadMove,
    ) -> Result<Box<dyn WorldHeadMovePlan>, WorldHeadMoveRefusal> {
        let mut admitted = ProjectionPlans::default();
        for projection in &self.0 {
            let plan = projection.admit(movement)?;
            let entry = plan.entry();
            if admitted.plans.is_empty() {
                admitted.entry = entry;
            } else if admitted.entry != entry {
                plan.settle(WorldHeadMoveFate::ProvenNoEffect);
                return Err(WorldHeadMoveRefusal {
                    code: "cross_branch_inconsistent".into(),
                    detail: "Declared projections disagree on the reachability of the head move."
                        .into(),
                });
            }
            admitted.plans.push(plan);
        }
        Ok(Box::new(admitted))
    }
}

#[derive(Debug, Default)]
struct ProjectionPlans {
    entry: Vec<u8>,
    plans: Vec<Box<dyn WorldHeadMovePlan>>,
}

impl WorldHeadMovePlan for ProjectionPlans {
    fn entry(&self) -> Vec<u8> {
        self.entry.clone()
    }

    fn settle(mut self: Box<Self>, fate: WorldHeadMoveFate) {
        for plan in self.plans.drain(..) {
            plan.settle(fate);
        }
    }
}

impl Drop for ProjectionPlans {
    fn drop(&mut self) {
        for plan in self.plans.drain(..) {
            plan.settle(WorldHeadMoveFate::ProvenNoEffect);
        }
    }
}
