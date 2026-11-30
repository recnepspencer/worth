//! What a fork was declared to be. Nothing here changes after declaration.
use super::{HomeForkDenial as Denial, HomeForkId};
use worth_foundational::facade::{
    EnvironmentIsolation, EnvironmentPosture, ForkPrincipalPolicy, HomeIncarnationDomain,
    HomeSeparatedIdentity, OutboundPosture,
};
use worth_runtime_world::facade::PinScope;

/// The bound on each recorded text.
pub(super) const MAXIMUM_TEXT_BYTES: usize = 1024;

/// The external identity that created a fork, recorded so its own authority
/// keeps bounding the fork after reopening.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HomeForkForker {
    issuer: String,
    subject: String,
}

impl HomeForkForker {
    pub fn new(issuer: String, subject: String) -> Self {
        Self { issuer, subject }
    }

    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HomeForkManifest {
    pub name: String,
    /// Minted for this fork alone; separates its identities from its origin's.
    pub domain: HomeIncarnationDomain,
    pub isolation: EnvironmentIsolation,
    pub principals: ForkPrincipalPolicy,
    /// The product branch the fork owns, reserved before it exists.
    pub branch: String,
    pub parent: Option<HomeForkId>,
    pub forker: HomeForkForker,
    /// The fork's own clock at creation, for a fork that keeps one.
    pub clock_unix_nanos: Option<u64>,
    /// When the Home's own maintenance clock ends the lease.
    pub lease_ends_unix_nanos: Option<u64>,
}

impl HomeForkManifest {
    /// The pin scope no other holder of this Home's pins can name by accident.
    pub fn pin_scope(&self) -> PinScope {
        let identity = self
            .domain
            .separate(HomeSeparatedIdentity::Custody, b"environment-fork-pin");
        let mut scope = [0; 8];
        scope.copy_from_slice(&identity[..8]);
        PinScope::new(u64::from_le_bytes(scope))
    }

    pub(super) fn validate(&self) -> Result<(), Denial> {
        let texts = [
            &self.name,
            &self.branch,
            &self.forker.issuer,
            &self.forker.subject,
        ];
        if texts.iter().any(|text| text.is_empty()) {
            return Err(Denial::NameEmpty);
        }
        if texts.iter().any(|text| text.len() > MAXIMUM_TEXT_BYTES) {
            return Err(Denial::NameTooLong);
        }
        Ok(())
    }
}

pub(super) const fn isolation_tag(isolation: EnvironmentIsolation) -> u8 {
    match (isolation.posture(), isolation.outbound()) {
        (EnvironmentPosture::Live, _) => 0,
        (EnvironmentPosture::Sandboxed, OutboundPosture::Captured) => 1,
        (EnvironmentPosture::Sandboxed, OutboundPosture::Blocked) => 2,
        (EnvironmentPosture::Sandboxed, OutboundPosture::LiveOutboundOverride) => 3,
    }
}

pub(super) const fn isolation_of(tag: u8) -> Option<EnvironmentIsolation> {
    Some(match tag {
        0 => EnvironmentIsolation::live(),
        1 => EnvironmentIsolation::sandboxed(OutboundPosture::Captured),
        2 => EnvironmentIsolation::sandboxed(OutboundPosture::Blocked),
        3 => EnvironmentIsolation::sandboxed(OutboundPosture::LiveOutboundOverride),
        _ => return None,
    })
}

pub(super) const fn principals_tag(policy: ForkPrincipalPolicy) -> u8 {
    match policy {
        ForkPrincipalPolicy::InheritProdPrincipals => 0,
        ForkPrincipalPolicy::ImpersonateInSandbox => 1,
    }
}

pub(super) const fn principals_of(tag: u8) -> Option<ForkPrincipalPolicy> {
    match tag {
        0 => Some(ForkPrincipalPolicy::InheritProdPrincipals),
        1 => Some(ForkPrincipalPolicy::ImpersonateInSandbox),
        _ => None,
    }
}
