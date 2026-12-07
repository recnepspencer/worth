//! The environments this runtime's branches belong to.
//!
//! A fork's branch is governed by its name from before it exists. The runtime
//! owns no fork: its Home installs the one catalog every decision reads.

use std::sync::Arc;

use worth_foundational::facade::{
    EnvironmentIsolation, ForkEffectScope, ForkPrincipalPolicy, HomeIncarnationDomain,
};
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_runtime_world::facade::ProductBranchIncarnation;

/// The suffix Query gives a product branch's own Relational branch.
pub(crate) const RELATIONAL_SUFFIX: &str = "-relational";

/// One fork, as the operations on its branch are decided.
#[derive(Clone, Debug)]
pub struct GovernedEnvironment {
    domain: HomeIncarnationDomain,
    isolation: EnvironmentIsolation,
    effects: Arc<ForkEffectScope>,
    principals: ForkPrincipalPolicy,
    origins: Arc<[ProductBranchIncarnation]>,
    forkers: Arc<[WorthQueryExternalPrincipalIdentity]>,
}

impl GovernedEnvironment {
    /// Empty `origins` fences a branch until its complete ancestry is bound.
    /// `effects` is read only when `isolation` is scoped.
    pub fn new(
        domain: HomeIncarnationDomain,
        isolation: EnvironmentIsolation,
        effects: Arc<ForkEffectScope>,
        principals: ForkPrincipalPolicy,
        origins: Arc<[ProductBranchIncarnation]>,
        forkers: Arc<[WorthQueryExternalPrincipalIdentity]>,
    ) -> Self {
        Self {
            domain,
            isolation,
            effects,
            principals,
            origins,
            forkers,
        }
    }

    pub const fn domain(&self) -> HomeIncarnationDomain {
        self.domain
    }

    pub const fn isolation(&self) -> EnvironmentIsolation {
        self.isolation
    }

    /// The classes a scoped fork sends.
    pub fn effects(&self) -> &Arc<ForkEffectScope> {
        &self.effects
    }

    pub const fn principals(&self) -> ForkPrincipalPolicy {
        self.principals
    }

    /// The immutable origin branches of this fork and its ancestors.
    pub fn origins(&self) -> &[ProductBranchIncarnation] {
        &self.origins
    }

    /// Its own forker first, then each ancestor's.
    pub fn forkers(&self) -> &[WorthQueryExternalPrincipalIdentity] {
        &self.forkers
    }
}

/// The Home's fork catalog, as the runtime consults it.
pub trait EnvironmentGovernance: std::fmt::Debug + Send + Sync {
    /// The fork `branch` belongs to. `None` is production.
    fn environment(&self, branch: &str) -> Option<Arc<GovernedEnvironment>>;

    /// The reading of the clock the fork of `branch` keeps, in Unix nanoseconds.
    fn clock_unix_nanos(&self, branch: &str) -> Option<u64>;

    /// Whether `target` may be created from `source`. A branch of a fork is
    /// derived only by a fork declared under it.
    fn admits_derivation(&self, source: &str, target: &str) -> bool;

    /// Whether a scoped fork still admits first contact for an unreserved effect.
    fn admits_scoped_dispatch_contact(&self, _branch: &str) -> bool {
        false
    }

    /// Whether the fork's owner has recorded a dry run to this target.
    fn admits_program_adoption(&self, branch: &str, target: &[u8; 32]) -> bool;
}

impl super::WorthQueryProductRuntime {
    /// Install the Home's catalog, once, before any recovered effect is read.
    pub fn install_environment_governance(
        &self,
        governance: Arc<dyn EnvironmentGovernance>,
    ) -> bool {
        self.fields()
            .root_identity
            .environments
            .set(governance)
            .is_ok()
    }

    /// The environment of the product branch named `branch`.
    pub fn environment_of(&self, branch: &str) -> Option<Arc<GovernedEnvironment>> {
        self.fields()
            .root_identity
            .environments
            .get()?
            .environment(branch)
    }

    /// The environment whose own Relational branch is `branch`.
    pub fn environment_of_relational(&self, branch: &str) -> Option<Arc<GovernedEnvironment>> {
        self.environment_of(branch.strip_suffix(RELATIONAL_SUFFIX)?)
    }

    /// Consult the Home's durable fork lifecycle under the branch commit lane.
    pub fn admits_scoped_dispatch_contact(&self, branch: &str) -> bool {
        self.fields()
            .root_identity
            .environments
            .get()
            .is_some_and(|governance| governance.admits_scoped_dispatch_contact(branch))
    }

    /// The clock reading of the environment whose own Relational branch is
    /// `branch`, when it keeps a clock.
    pub fn environment_clock_of_relational(&self, branch: &str) -> Option<u64> {
        self.fields()
            .root_identity
            .environments
            .get()?
            .clock_unix_nanos(branch.strip_suffix(RELATIONAL_SUFFIX)?)
    }

    /// Production branches adopt normally. A fork needs its recorded dry run.
    pub fn admits_environment_program_adoption(&self, branch: &str, target: &[u8; 32]) -> bool {
        self.fields()
            .root_identity
            .environments
            .get()
            .is_none_or(|governance| governance.admits_program_adoption(branch, target))
    }

    pub(super) fn admits_derivation(&self, source: &str, target: &str) -> bool {
        match self.fields().root_identity.environments.get() {
            Some(governance) => governance.admits_derivation(source, target),
            None => true,
        }
    }
}
