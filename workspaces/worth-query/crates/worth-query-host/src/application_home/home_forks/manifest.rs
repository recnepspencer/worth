//! What a fork was declared to be. Nothing here changes after declaration.
use super::{HomeForkDenial as Denial, HomeForkId};
use worth_foundational::facade::{
    EnvironmentIsolation, EnvironmentPosture, ForkEffectScope, ForkPrincipalPolicy,
    HomeIncarnationDomain, HomeSeparatedIdentity, OutboundPosture,
};
use worth_runtime_world::facade::PinScope;

/// The bound on each recorded text.
pub(super) const MAXIMUM_TEXT_BYTES: usize = 1024;
/// The bound on the classes one scoped fork admits.
pub(super) const MAXIMUM_EFFECT_CLASSES: usize = 32;
/// The bound on one admitted class's identifier.
pub(super) const MAXIMUM_EFFECT_CLASS_BYTES: usize = 256;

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
    /// The classes a scoped fork sends. Empty unless the isolation is scoped.
    pub effects: ForkEffectScope,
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
        if self.effects.classes().any(str::is_empty) {
            return Err(Denial::NameEmpty);
        }
        if self.effects.classes().len() > MAXIMUM_EFFECT_CLASSES
            || self
                .effects
                .classes()
                .any(|class| class.len() > MAXIMUM_EFFECT_CLASS_BYTES)
        {
            return Err(Denial::NameTooLong);
        }
        match is_scoped(self.isolation) || self.effects.is_empty() {
            true => Ok(()),
            false => Err(Denial::Malformed),
        }
    }
}

/// Whether the isolation sends only the classes its manifest's scope admits.
pub(super) const fn is_scoped(isolation: EnvironmentIsolation) -> bool {
    matches!(isolation.outbound(), OutboundPosture::Scoped)
}

/// One tag per isolation a fork can be declared with. A scoped isolation's
/// tag is followed by its admitted classes; no other tag is.
pub(super) const fn isolation_tag(isolation: EnvironmentIsolation) -> u8 {
    match (isolation.posture(), isolation.outbound()) {
        (EnvironmentPosture::Live, OutboundPosture::Scoped) => 4,
        (EnvironmentPosture::Live, _) => 0,
        (EnvironmentPosture::Sandboxed, OutboundPosture::Captured) => 1,
        (EnvironmentPosture::Sandboxed, OutboundPosture::Blocked) => 2,
        (EnvironmentPosture::Sandboxed, OutboundPosture::LiveOutboundOverride) => 3,
        (EnvironmentPosture::Sandboxed, OutboundPosture::Scoped) => 5,
    }
}

pub(super) const fn isolation_of(tag: u8) -> Option<EnvironmentIsolation> {
    Some(match tag {
        0 => EnvironmentIsolation::live(),
        1 => EnvironmentIsolation::sandboxed(OutboundPosture::Captured),
        2 => EnvironmentIsolation::sandboxed(OutboundPosture::Blocked),
        3 => EnvironmentIsolation::sandboxed(OutboundPosture::LiveOutboundOverride),
        4 => EnvironmentIsolation::live().scoped(),
        5 => EnvironmentIsolation::sandboxed(OutboundPosture::Scoped),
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
