//! The authored description of a fork.

use std::marker::PhantomData;
use std::time::Duration;

use worth_foundational::facade::{EnvironmentIsolation, ForkPrincipalPolicy, OutboundPosture};

use super::typestate::{Live, Sandboxed};
use worth_runtime_world::facade::TagName;

/// The frontier a fork starts from.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum ForkOrigin {
    /// The head of the Session's branch.
    #[default]
    LiveHead,
    /// What an immutable tag binds, however far the Home has moved since.
    AtTag(TagName),
}

/// Who may act inside a live fork. Impersonation is not among the choices.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LiveForkPrincipalPolicy {
    InheritProdPrincipals,
}

/// How long a fork keeps its root, on the Home's own clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BranchLease(Duration);

impl BranchLease {
    pub const fn hours(hours: u32) -> Self {
        Self(Duration::from_secs(hours as u64 * 3_600))
    }

    pub const fn lasting(duration: Duration) -> Self {
        Self(duration)
    }

    pub(super) fn ends_after(self, now_unix_nanos: u64) -> Option<u64> {
        let nanos = u64::try_from(self.0.as_nanos()).ok()?;
        now_unix_nanos.checked_add(nanos)
    }
}

/// A fork to create. A sandbox captures outbound effects and inherits
/// production's principals unless the specification says otherwise.
///
/// A sandbox may impersonate a principal. A live fork may not.
///
/// ```
/// use worth_query_host::facade::forks::{ForkPrincipalPolicy, ForkSpec};
/// let _ = ForkSpec::sandbox("drill").principals(ForkPrincipalPolicy::ImpersonateInSandbox);
/// ```
///
/// ```compile_fail,E0308
/// use worth_query_host::facade::forks::{ForkPrincipalPolicy, ForkSpec};
/// let _ = ForkSpec::live("drill").principals(ForkPrincipalPolicy::ImpersonateInSandbox);
/// ```
pub struct ForkSpec<Posture> {
    pub(super) name: String,
    pub(super) origin: ForkOrigin,
    pub(super) isolation: EnvironmentIsolation,
    pub(super) principals: ForkPrincipalPolicy,
    pub(super) clock_frozen_at_origin: bool,
    pub(super) lease: Option<BranchLease>,
    posture: PhantomData<fn() -> Posture>,
}

impl<Posture> ForkSpec<Posture> {
    fn named(name: &str, isolation: EnvironmentIsolation) -> Self {
        Self {
            name: name.to_owned(),
            origin: ForkOrigin::LiveHead,
            isolation,
            principals: ForkPrincipalPolicy::InheritProdPrincipals,
            clock_frozen_at_origin: false,
            lease: None,
            posture: PhantomData,
        }
    }

    pub fn origin(mut self, origin: ForkOrigin) -> Self {
        self.origin = origin;
        self
    }

    /// End the fork's lease on its own. Without one the fork stays until it is
    /// discarded.
    pub fn lease(mut self, lease: BranchLease) -> Self {
        self.lease = Some(lease);
        self
    }
}

impl ForkSpec<Sandboxed> {
    pub fn sandbox(name: &str) -> Self {
        Self::named(
            name,
            EnvironmentIsolation::sandboxed(OutboundPosture::Captured),
        )
    }

    /// Give the fork a durable clock of its own, stopped where it starts.
    /// Operations in the fork are admitted at its reading; credentials and the
    /// lease stay on the Home's clock.
    pub fn clock_frozen_at_origin(mut self) -> Self {
        self.clock_frozen_at_origin = true;
        self
    }

    /// `LiveOutboundOverride` needs its own ability when the fork is created.
    pub fn outbound(mut self, posture: OutboundPosture) -> Self {
        self.isolation = EnvironmentIsolation::sandboxed(posture);
        self
    }

    pub fn principals(mut self, policy: ForkPrincipalPolicy) -> Self {
        self.principals = policy;
        self
    }
}

impl ForkSpec<Live> {
    pub fn live(name: &str) -> Self {
        Self::named(name, EnvironmentIsolation::live())
    }

    pub fn principals(self, policy: LiveForkPrincipalPolicy) -> Self {
        match policy {
            LiveForkPrincipalPolicy::InheritProdPrincipals => self,
        }
    }
}
