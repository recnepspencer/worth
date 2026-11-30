//! Whole-Home copy-on-write forks and their isolation posture, as
//! `worth_query_host::facade::forks` ships them. `AtTag` and promotion are
//! still targets.

use crate::{
    AuthContext, InstallableProgram, MergeDenial, MigrationPlan, MigrationPlanDigest, Principal,
    RequestScope, Session, TagName,
};
use std::convert::Infallible;
use std::marker::PhantomData;

/// No effect leaves the fork.
pub struct Sandboxed;
/// The fork may hold the ability to originate real effects.
pub struct Live;
/// The fork's changes may be promoted to a Home of the same program.
pub struct Promotable;
/// The fork exists to try a migration and can never be promoted.
pub struct DryRunOnly;

/// The frontier a fork starts from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForkOrigin {
    LiveHead,
    AtTag(TagName),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundPosture {
    /// Record outbound payloads in the fork and call no provider.
    Captured,
    /// Refuse outbound dispatch.
    Blocked,
    /// Send what the fork itself commits. Inherited effects stay quarantined.
    LiveOutboundOverride,
}

/// Who may act inside a sandbox. The forker's own ceiling always applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForkPrincipalPolicy {
    InheritProdPrincipals,
    ImpersonateInSandbox,
}

/// Who may act inside a live fork. Impersonation is not among the choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveForkPrincipalPolicy {
    InheritProdPrincipals,
}

/// How long an environment fork keeps its root pinned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BranchLease {
    hours: u32,
}

impl BranchLease {
    pub const fn hours(hours: u32) -> Self {
        Self { hours }
    }
}

/// The authored description of a fork.
pub struct ForkSpec<Posture> {
    _name: String,
    origin: ForkOrigin,
    lease: Option<BranchLease>,
    posture: PhantomData<Posture>,
}

impl<Posture> ForkSpec<Posture> {
    fn named(name: &str) -> Self {
        Self {
            _name: name.to_owned(),
            origin: ForkOrigin::LiveHead,
            lease: None,
            posture: PhantomData,
        }
    }

    pub fn origin(mut self, origin: ForkOrigin) -> Self {
        self.origin = origin;
        self
    }

    pub fn lease(mut self, lease: BranchLease) -> Self {
        self.lease = Some(lease);
        self
    }
}

impl ForkSpec<Sandboxed> {
    pub fn sandbox(name: &str) -> Self {
        Self::named(name)
    }

    /// Run the fork on a durable clock stopped at its origin.
    pub fn clock_frozen_at_origin(self) -> Self {
        self
    }

    pub fn outbound(self, _posture: OutboundPosture) -> Self {
        self
    }

    pub fn principals(self, _policy: ForkPrincipalPolicy) -> Self {
        self
    }
}

impl ForkSpec<Live> {
    pub fn live(name: &str) -> Self {
        Self::named(name)
    }

    pub fn principals(self, _policy: LiveForkPrincipalPolicy) -> Self {
        self
    }
}

/// A linear fork of one program's Home.
pub struct Fork<P: InstallableProgram, Posture, Promotion = Promotable> {
    pub(crate) issued: Infallible,
    kind: PhantomData<(P, Posture, Promotion)>,
}

/// A Session in a fork, which holds the fork's root until it is dropped.
pub struct ForkSession<'fork, P: InstallableProgram> {
    session: Session<'fork, P>,
}

impl<'fork, P: InstallableProgram> std::ops::Deref for ForkSession<'fork, P> {
    type Target = Session<'fork, P>;

    fn deref(&self) -> &Self::Target {
        &self.session
    }
}

/// Outbound payloads a sandbox recorded instead of sending.
pub struct CapturedOutbound {
    _issued: Infallible,
}

/// The fork's own durable clock.
pub struct ForkClock {
    _issued: Infallible,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationDryRunReport {
    pub plan_digest: MigrationPlanDigest,
    pub records_checked: u64,
    pub records_repaired: u64,
    pub selection_work: u64,
}

/// A dry run's successor fork, or the unchanged predecessor and the refusal.
pub type DryRunOutcome<P, Next> = Result<
    (Fork<Next, Sandboxed, DryRunOnly>, MigrationDryRunReport),
    (Fork<P, Sandboxed, Promotable>, MergeDenial),
>;

impl<P: InstallableProgram, Posture, Promotion> Fork<P, Posture, Promotion> {
    pub fn session(
        &self,
        _principal: &Principal,
        _scope: &RequestScope,
    ) -> Result<ForkSession<'_, P>, MergeDenial> {
        match self.issued {}
    }

    /// Release the fork, or return it with the refusal.
    pub fn discard(self, _auth: &AuthContext) -> Result<(), (Self, MergeDenial)> {
        match self.issued {}
    }
}

impl<P: InstallableProgram, Promotion> Fork<P, Sandboxed, Promotion> {
    pub fn captured_outbound(
        &self,
        _session: &Session<'_, P>,
    ) -> Result<CapturedOutbound, MergeDenial> {
        match self.issued {}
    }

    pub fn clock(&self) -> ForkClock {
        match self.issued {}
    }
}

impl<P: InstallableProgram> Fork<P, Sandboxed, Promotable> {
    /// Try a migration on this fork. A refusal returns the fork unchanged.
    pub fn into_dry_run<Next: InstallableProgram>(
        self,
        _auth: &AuthContext,
        _plan: MigrationPlan<P, Next>,
    ) -> DryRunOutcome<P, Next> {
        match self.issued {}
    }
}
