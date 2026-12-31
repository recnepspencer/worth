//! Environment forks, privileged branch forks/deletes, and installed program transitions on `OpsHome`.

use std::sync::Arc;

use worth_authz::Ability;
use worth_home::{DeleteNote, ForkNote, ForkPlan, ForkProtection, OpenReport, Receipt};
use worth_id::{BranchId, EntityId};
use worth_query_decl::lowering::{
    Declares, GovernanceWritten, Permanent, Record, RecordWriter, Transition, WorthRecord,
};
use worth_query_decl::WorthProgram;
use worth_query_host::{Error, Home, InstalledTransition, Session};
use worth_query_runtime::{
    error_from_inner, governance_record_write, Core, ErrorInner, HomeConfig, RuntimeHome,
    RuntimeScheduleWrite, RuntimeSession,
};
use worth_relational::{DurabilityPolicy, ForkGrantCeiling};
use worth_store::Media;

use super::OpsHome;

fn fork_named(
    core: &Core,
    (from, by): (BranchId, EntityId),
    protection: ForkProtection,
    name: &str,
    durability: DurabilityPolicy,
    ceiling: ForkGrantCeiling,
) -> Result<BranchId, Error> {
    let plan = ForkPlan {
        durability,
        ceiling,
        protection,
        by: Some(by),
    };
    Ok(core.rel.fork(from, plan, ForkNote::Name(name.to_owned()))?)
}

impl<P: WorthProgram> OpsHome<'_, P> {
    /// Seeds fresh media with this home's published state under a distinct home id.
    #[inline]
    pub fn environment_fork(
        &self,
        media: impl Media + 'static,
        config: HomeConfig,
    ) -> Result<(Home<P>, OpenReport), Error> {
        let (core, report) = self.core().environment_fork(Arc::new(media), config)?;
        let home = <Home<P> as RuntimeHome<P>>::fork_with_core(self.home, core)?;
        Ok((home, report))
    }

    /// Authorizes a durable feature fork to send external effects and write keyed records.
    #[inline]
    pub fn fork_feature(&self, source: &Session<P>, name: &str) -> Result<BranchId, Error> {
        let core = self.core();
        if !Arc::ptr_eq(core, source.runtime_core()) {
            return Err(error_from_inner(ErrorInner::BranchName { exists: false }));
        }
        let from = source.runtime_branch()?;
        source.runtime_require_branch(from, Ability::Enter)?;
        if !core.rel.branch(from)?.dispatches() {
            core.require_live(from)?;
        }
        fork_named(
            core,
            (from, source.principal()),
            ForkProtection::Feature(core.program.protection_for(name), source.runtime_reader()),
            name,
            DurabilityPolicy::PowerLossDurable,
            ForkGrantCeiling::inherit_all(),
        )
    }

    /// Shares the admitted branch head in a durable, permanently inert environment.
    #[inline]
    pub fn fork_environment(&self, source: &Session<P>, name: &str) -> Result<BranchId, Error> {
        let core = self.core();
        if !Arc::ptr_eq(core, source.runtime_core()) {
            return Err(error_from_inner(ErrorInner::BranchName { exists: false }));
        }
        core.require_open()?;
        let from = source.runtime_branch()?;
        let reader = source.runtime_reader();
        let protection = ForkProtection::Environment(core.program.protection_for(name), reader);
        fork_named(
            core,
            (from, source.principal()),
            protection,
            name,
            DurabilityPolicy::PowerLossDurable,
            ForkGrantCeiling::inherit_all(),
        )
    }

    /// Deletes exact `branch` as `session` on this open Home.
    #[inline]
    pub fn delete_branch_by_id(
        &self,
        session: &Session<P>,
        branch: BranchId,
    ) -> Result<Receipt, Error> {
        let core = self.core();
        if !Arc::ptr_eq(core, session.runtime_core()) {
            return Err(error_from_inner(ErrorInner::BranchName { exists: false }));
        }
        session.runtime_require_branch(branch, Ability::Delete)?;
        Ok(core
            .rel
            .delete_branch(branch, Some(session.principal()), DeleteNote::Held)?)
    }

    /// Deletes exact `branch` as `session` and updates permanent governed keyed
    /// record `R` atomically.
    #[inline]
    pub fn delete_branch_with_record<
        R: WorthRecord<Expiry = Permanent, Writer = GovernanceWritten>,
    >(
        &self,
        session: &Session<P>,
        branch: BranchId,
        key: &R::Key,
        update: impl Fn(Option<R>) -> Result<Option<R>, Error> + Send + Sync + 'static,
    ) -> Result<Receipt, Error>
    where
        P: Declares<Record, R>,
    {
        if !worth_query_runtime::admit_record_writer(
            true,
            R::RECORD.writer() == RecordWriter::Governance,
        ) {
            return Err(Error::unsupported(
                R::ROW_NAME,
                "action-written records cannot be written by delete_branch_with_record; declare `#[worth(governed)]`",
            ));
        }
        let core = self.core();
        if !Arc::ptr_eq(core, session.runtime_core()) {
            return Err(error_from_inner(ErrorInner::BranchName { exists: false }));
        }
        session.runtime_require_branch(branch, Ability::Delete)?;
        let layout = core.lowered.home(R::ROW_NAME)?.clone();
        let encoded = R::encode_record_key(key)?;
        let hook = governance_record_write(layout, &encoded, move |cur, _| update(cur))?;
        Ok(core.rel.delete_branch_with_writes(
            branch,
            Some(session.principal()),
            DeleteNote::Held,
            hook,
        )?)
    }

    /// Runs installed program transition `T` on `branch` as `principal`.
    #[inline]
    pub fn run_transition<T: InstalledTransition<P>>(
        &self,
        principal: EntityId,
        branch: BranchId,
        input: T,
    ) -> Result<(T::Output, Receipt), T::Refusal> {
        let resources = self.resources().get().ok_or_else(|| {
            Error::unsupported(
                "resources",
                "home resources are not yet initialized; finish HomeBuilder::open before running transitions",
            )
        })?;
        <Home<P> as RuntimeScheduleWrite<P, Transition>>::run_transition(
            self.core(),
            principal,
            branch,
            resources,
            input,
            T::apply,
        )
    }
}
