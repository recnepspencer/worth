//! Whose authority a transaction runs under. Exactly one of these holds,
//! and every question a transaction asks of its authority is answered by
//! an exhaustive match here, so no call site can consult one role and
//! forget another.

use worth_authz::Audience;
use worth_value::Timestamp;

/// The one principal, if any, a transaction acts, discloses or is
/// accounted for as.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TxAuthority {
    /// Trusted platform work: no principal is admitted, disclosed to or
    /// accounted for (maintenance, reconciliation, an unadmitted merge).
    SystemHome,
    /// The principal a session was begun for, or the definer a schedule
    /// firing runs as: every write it makes is admitted at seal.
    Principal(Audience),
    /// The principal an unauthenticated program transition was authorized
    /// for: what the transition reads is disclosed to it, but its writes
    /// are the program's, never admitted as this principal's.
    ObservedTransition(Audience),
    /// The principal a merge movement was admitted for: the commit is
    /// accounted to it and its class floors are read as it, but it
    /// discloses to no one and its writes are the merge's.
    MergeMovement(Audience),
}

impl TxAuthority {
    /// A transaction opened as `actor`, or as trusted platform work.
    pub(crate) fn opened(actor: Option<Audience>) -> Self {
        actor.map_or(Self::SystemHome, Self::Principal)
    }

    /// A program transition authorized for `observer`. A bound principal
    /// keeps acting as itself.
    pub(crate) fn observing(self, observer: Audience) -> Self {
        match self {
            Self::SystemHome | Self::ObservedTransition(_) => Self::ObservedTransition(observer),
            Self::Principal(_) | Self::MergeMovement(_) => self,
        }
    }

    /// A merge movement admitted for `mover`, or for no one. A bound
    /// principal or an observed transition keeps its own authority.
    pub(crate) fn admitted(self, mover: Option<Audience>) -> Self {
        match (self, mover) {
            (Self::SystemHome | Self::MergeMovement(_), Some(mover)) => Self::MergeMovement(mover),
            (Self::MergeMovement(_), None) => Self::SystemHome,
            (Self::SystemHome | Self::Principal(_) | Self::ObservedTransition(_), _) => self,
        }
    }

    /// Whom the transaction's reads are disclosed to.
    pub(crate) fn disclosure_audience(self) -> Option<Audience> {
        match self {
            Self::Principal(audience) | Self::ObservedTransition(audience) => Some(audience),
            Self::SystemHome | Self::MergeMovement(_) => None,
        }
    }

    /// The principal whose rights admit every write the commit makes.
    pub(crate) fn write_actor(self) -> Option<Audience> {
        match self {
            Self::Principal(actor) => Some(actor),
            Self::SystemHome | Self::ObservedTransition(_) | Self::MergeMovement(_) => None,
        }
    }

    /// The principal the commit is made for: gates, approvals and the
    /// commit's account name it.
    pub(crate) fn account_principal(self) -> Option<Audience> {
        match self {
            Self::Principal(audience)
            | Self::ObservedTransition(audience)
            | Self::MergeMovement(audience) => Some(audience),
            Self::SystemHome => None,
        }
    }

    /// Whether sealing must read the clock: a disclosed decision is
    /// time-sensitive and is judged again as of the seal.
    pub(crate) fn requires_clock(self) -> bool {
        match self {
            Self::Principal(_) | Self::ObservedTransition(_) => true,
            Self::SystemHome | Self::MergeMovement(_) => false,
        }
    }

    /// The same authority judged at `now`. A merge movement stays judged
    /// at the instant it was admitted.
    pub(crate) fn as_of(self, now: Timestamp) -> Self {
        match self {
            Self::Principal(actor) => Self::Principal(actor.as_of(now)),
            Self::ObservedTransition(observer) => Self::ObservedTransition(observer.as_of(now)),
            Self::SystemHome | Self::MergeMovement(_) => self,
        }
    }
}
