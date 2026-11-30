//! The pure decisions that keep a fork's effects inside it.
//!
//! An environment is the production Home or one fork of it. Production carries
//! no isolation. Every committed effect is owned by the environment whose
//! branch committed it, and only that environment may act on it.

/// Whether a fork may originate real external effects at all.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EnvironmentPosture {
    /// No effect leaves the fork unless its outbound posture says otherwise.
    Sandboxed,
    /// The fork's own effects reach their external owners.
    Live,
}

/// What a sandbox does with an external effect one of its commits declares.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutboundPosture {
    /// Keep the payload in the fork and contact no provider.
    Captured,
    /// Refuse the contact.
    Blocked,
    /// Contact the provider for effects this fork originates. Inherited
    /// effects stay quarantined.
    LiveOutboundOverride,
}

/// Who may act inside a sandbox. The forker's ceiling applies either way.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ForkPrincipalPolicy {
    InheritProdPrincipals,
    ImpersonateInSandbox,
}

/// What happens to one committed effect.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutboundDecision {
    Dispatch,
    Capture,
    Block,
    /// Another environment owns the effect.
    Quarantine,
}

/// A fork's immutable isolation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EnvironmentIsolation {
    posture: EnvironmentPosture,
    outbound: OutboundPosture,
}

impl EnvironmentIsolation {
    pub const fn sandboxed(outbound: OutboundPosture) -> Self {
        Self {
            posture: EnvironmentPosture::Sandboxed,
            outbound,
        }
    }

    /// A live fork dispatches what it originates.
    pub const fn live() -> Self {
        Self {
            posture: EnvironmentPosture::Live,
            outbound: OutboundPosture::LiveOutboundOverride,
        }
    }

    pub const fn posture(self) -> EnvironmentPosture {
        self.posture
    }

    pub const fn outbound(self) -> OutboundPosture {
        self.outbound
    }

    /// Decide an effect owned by the environment `owner` isolates, asked for
    /// by `acting`. `None` is production.
    pub fn decide<Environment: PartialEq>(
        acting: &Environment,
        owner: &Environment,
        isolation: Option<Self>,
    ) -> OutboundDecision {
        if acting != owner {
            return OutboundDecision::Quarantine;
        }
        match isolation {
            None => OutboundDecision::Dispatch,
            Some(isolation) => match isolation.outbound {
                OutboundPosture::Captured => OutboundDecision::Capture,
                OutboundPosture::Blocked => OutboundDecision::Block,
                OutboundPosture::LiveOutboundOverride => OutboundDecision::Dispatch,
            },
        }
    }

    /// Whether a fork of an environment isolated by `parent` may be isolated
    /// by `self`. A child never reaches further than its parent.
    pub const fn admits_under(self, parent: Option<Self>) -> bool {
        match parent {
            None => true,
            Some(parent) => {
                let posture = matches!(
                    (parent.posture, self.posture),
                    (EnvironmentPosture::Live, _)
                        | (EnvironmentPosture::Sandboxed, EnvironmentPosture::Sandboxed)
                );
                let outbound = matches!(
                    (parent.outbound, self.outbound),
                    (OutboundPosture::LiveOutboundOverride, _)
                        | (
                            OutboundPosture::Captured | OutboundPosture::Blocked,
                            OutboundPosture::Captured | OutboundPosture::Blocked
                        )
                );
                posture && outbound
            }
        }
    }
}
