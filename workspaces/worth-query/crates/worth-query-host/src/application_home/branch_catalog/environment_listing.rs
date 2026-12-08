//! Read-only disclosure of a Home's active environment forks.
use std::num::NonZeroUsize;

use crate::application_home::{HomeForkDenial, HomeForkId};
use worth_foundational::facade::HomeIncarnationDomain;
use worth_query_declaration::facade::application_query::HistoryRefValue;
use worth_query_execution::facade::application_home_integration::{
    disclose_tagged, home_product_branch, WorthQueryBranchCatalogDenial,
};

use super::decision::{operate, BranchOperation};
use super::BranchAbility;
use crate::application_home::environment_fork::{
    maintenance_time, origin_branch, EnvironmentPosture, ForkDenial, OutboundPosture,
    SessionBranches,
};
use crate::program::InstallableProgram;
use worth_runtime_world::facade::LeaseState;

/// A fork's descriptive identity, immutable base, and lease and effect posture.
/// It can be serialized for display and confers no authority to open the fork.
///
/// ```compile_fail,E0277
/// use worth_query_host::facade::branches::EnvironmentForkEntry;
/// fn deserializable<T: serde::de::DeserializeOwned>() {}
/// deserializable::<EnvironmentForkEntry>();
/// ```
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct EnvironmentForkEntry {
    name: String,
    #[serde(serialize_with = "domain_bytes")]
    incarnation_domain: HomeIncarnationDomain,
    ordinal: u64,
    parent_fork_ordinal: Option<u64>,
    base: HistoryRefValue,
    #[serde(with = "LeaseStateValue")]
    lease_state: LeaseState,
    lease_ends_unix_nanos: Option<u64>,
    #[serde(with = "EnvironmentPostureValue")]
    environment_posture: EnvironmentPosture,
    #[serde(with = "OutboundPostureValue")]
    outbound_posture: OutboundPosture,
    admitted_effects: Vec<String>,
}

impl EnvironmentForkEntry {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub const fn incarnation_domain(&self) -> HomeIncarnationDomain {
        self.incarnation_domain
    }

    /// The fork's declaration position in this Home's catalog.
    pub const fn ordinal(&self) -> u64 {
        self.ordinal
    }

    /// The catalog ordinal of the parent environment, if this is a nested fork.
    pub const fn parent_fork_ordinal(&self) -> Option<u64> {
        self.parent_fork_ordinal
    }

    /// The exact source commit cut by this fork, even after the source moves.
    pub const fn base(&self) -> HistoryRefValue {
        self.base
    }

    pub const fn lease_state(&self) -> LeaseState {
        self.lease_state
    }

    pub const fn lease_ends_unix_nanos(&self) -> Option<u64> {
        self.lease_ends_unix_nanos
    }

    pub const fn environment_posture(&self) -> EnvironmentPosture {
        self.environment_posture
    }

    pub const fn outbound_posture(&self) -> OutboundPosture {
        self.outbound_posture
    }

    /// The effect classes a scoped fork sends, in canonical order. Empty for
    /// every other posture.
    pub fn admitted_effects(&self) -> &[String] {
        &self.admitted_effects
    }
}

fn domain_bytes<S: serde::Serializer>(
    domain: &HomeIncarnationDomain,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(&domain.bytes(), serializer)
}

#[derive(serde::Serialize)]
#[serde(remote = "LeaseState")]
enum LeaseStateValue {
    Active,
    Expiring,
    Expired,
}

#[derive(serde::Serialize)]
#[serde(remote = "EnvironmentPosture")]
enum EnvironmentPostureValue {
    Sandboxed,
    Live,
}

#[derive(serde::Serialize)]
#[serde(remote = "OutboundPosture")]
enum OutboundPostureValue {
    Captured,
    Blocked,
    LiveOutboundOverride,
    Scoped,
}

/// Active environment forks in name order.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct EnvironmentForkPage {
    forks: Vec<EnvironmentForkEntry>,
    next_after: Option<String>,
}

impl EnvironmentForkPage {
    pub fn forks(&self) -> &[EnvironmentForkEntry] {
        &self.forks
    }

    pub fn next_after(&self) -> Option<&str> {
        self.next_after.as_deref()
    }
}

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Page the Home's active forks by name, strictly after `after`.
    /// Requires the same serving-branch read ability as product branch listing.
    /// Elapsed or fenced leases are omitted even before maintenance releases them.
    pub fn list_environment_forks(
        &self,
        after: Option<&str>,
        limit: NonZeroUsize,
    ) -> Result<EnvironmentForkPage, ForkDenial> {
        operate(self.session, |operation| {
            operation.require(BranchAbility::ReadBranches)?;
            Ok(operation.environment_fork_page(after, limit))
        })
        .map_err(ForkDenial::Origin)?
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    fn environment_fork_page(
        &self,
        after: Option<&str>,
        limit: NonZeroUsize,
    ) -> Result<EnvironmentForkPage, ForkDenial> {
        let environments = self.session.home.environments();
        let _turn = environments.lifecycle();
        let now = maintenance_time(self.graph)?;
        let (entries, more) =
            environments
                .catalog()
                .active_page(self.execution, after, limit, now)?;
        let forks = entries
            .into_iter()
            .map(|entry| {
                let manifest = &entry.manifest;
                let origin = self
                    .installed(&origin_branch(&manifest.branch))
                    .map_err(ForkDenial::Origin)?
                    .ok_or(HomeForkDenial::Malformed)?;
                let origin = self
                    .observe(home_product_branch(origin))
                    .map_err(ForkDenial::Origin)?;
                // Like a tag, the immutable origin reference is cut from the source commit.
                let base = disclose_tagged(self.graph, self.execution, &origin).map_err(
                    |cause: WorthQueryBranchCatalogDenial| ForkDenial::Origin(cause.into()),
                )?;
                Ok(EnvironmentForkEntry {
                    name: manifest.name.clone(),
                    incarnation_domain: manifest.domain,
                    ordinal: entry.id.ordinal(),
                    parent_fork_ordinal: manifest.parent.map(HomeForkId::ordinal),
                    base,
                    lease_state: LeaseState::Active,
                    lease_ends_unix_nanos: manifest.lease_ends_unix_nanos,
                    environment_posture: manifest.isolation.posture(),
                    outbound_posture: manifest.isolation.outbound(),
                    admitted_effects: manifest.effects.classes().map(str::to_owned).collect(),
                })
            })
            .collect::<Result<Vec<_>, ForkDenial>>()?;
        let next_after = forks.last().filter(|_| more).map(|fork| fork.name.clone());
        Ok(EnvironmentForkPage { forks, next_after })
    }
}
