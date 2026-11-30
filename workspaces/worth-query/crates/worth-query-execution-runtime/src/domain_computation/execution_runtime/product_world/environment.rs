//! The environments this runtime's branches belong to.
//!
//! A fork's branch is governed by its name from before it exists. The runtime
//! owns no fork: its Home installs the one catalog every decision reads.

use std::sync::Arc;

use worth_foundational::facade::{
    EnvironmentIsolation, ForkPrincipalPolicy, HomeIncarnationDomain,
};
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_runtime_world::facade::ProductBranchIncarnation;

/// The suffix Query gives a product branch's own Relational branch.
const RELATIONAL_SUFFIX: &str = "-relational";

/// One fork, as the operations on its branch are decided.
#[derive(Clone, Debug)]
pub struct GovernedEnvironment {
    domain: HomeIncarnationDomain,
    isolation: EnvironmentIsolation,
    principals: ForkPrincipalPolicy,
    origin: Option<ProductBranchIncarnation>,
    forkers: Arc<[WorthQueryExternalPrincipalIdentity]>,
}

impl GovernedEnvironment {
    /// `origin` is absent until the fork's origin branch exists; `forkers` are this fork's creator and the creator of every ancestor.
    pub fn new(
        domain: HomeIncarnationDomain,
        isolation: EnvironmentIsolation,
        principals: ForkPrincipalPolicy,
        origin: Option<ProductBranchIncarnation>,
        forkers: Arc<[WorthQueryExternalPrincipalIdentity]>,
    ) -> Self {
        Self {
            domain,
            isolation,
            principals,
            origin,
            forkers,
        }
    }

    pub const fn domain(&self) -> HomeIncarnationDomain {
        self.domain
    }

    pub const fn isolation(&self) -> EnvironmentIsolation {
        self.isolation
    }

    pub const fn principals(&self) -> ForkPrincipalPolicy {
        self.principals
    }

    /// The branch that stays at the fork's origin frontier.
    pub const fn origin(&self) -> Option<ProductBranchIncarnation> {
        self.origin
    }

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
}

impl super::WorthQueryProductRuntime {
    /// Install the Home's catalog, once, before any recovered effect is read.
    pub fn install_environment_governance(
        &self,
        governance: Arc<dyn EnvironmentGovernance>,
    ) -> bool {
        self.fields().environments.set(governance).is_ok()
    }

    /// The environment of the product branch named `branch`.
    pub fn environment_of(&self, branch: &str) -> Option<Arc<GovernedEnvironment>> {
        self.fields().environments.get()?.environment(branch)
    }

    /// The environment whose own Relational branch is `branch`.
    pub fn environment_of_relational(&self, branch: &str) -> Option<Arc<GovernedEnvironment>> {
        self.environment_of(branch.strip_suffix(RELATIONAL_SUFFIX)?)
    }

    /// The clock reading of the environment whose own Relational branch is
    /// `branch`, when it keeps a clock.
    pub fn environment_clock_of_relational(&self, branch: &str) -> Option<u64> {
        self.fields()
            .environments
            .get()?
            .clock_unix_nanos(branch.strip_suffix(RELATIONAL_SUFFIX)?)
    }

    pub(super) fn admits_derivation(&self, source: &str, target: &str) -> bool {
        match self.fields().environments.get() {
            Some(governance) => governance.admits_derivation(source, target),
            None => true,
        }
    }
}
