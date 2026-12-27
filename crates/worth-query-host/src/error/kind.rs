//! What kind of refusal an [`Error`] is, for a consumer to act on without
//! reading its text: the kind its owner's spec row states, so the code and
//! the kind of a refusal never disagree. A gate refusal also names the
//! gate and may disclose a static rule tag through its spec.

use worth_authz::GateId;
use worth_id::{HomeId, RefusalKind};
use worth_relational::Error as Rel;

use super::Error;

impl Error {
    /// What kind of refusal this is: [`ErrorSpec::kind`](worth_id::ErrorSpec)
    /// of [`Error::spec`].
    pub fn kind(&self) -> RefusalKind {
        self.spec().kind
    }

    /// The gate that refused, when this is a [`RefusalKind::Gate`] refusal;
    /// compare it with the declared gate's id.
    pub fn gate(&self) -> Option<GateId> {
        let Self::Relational(error) = self else {
            return None;
        };
        gate_of(error)
    }

    /// The effect whose dispatch no longer stands (settled, parked,
    /// withdrawn or never sent from its branch), when that is why a
    /// commit relying on it refused. A right the asker is missing is a
    /// [`RefusalKind::Authz`] refusal instead.
    pub fn closed_effect(&self) -> Option<u64> {
        let Self::Relational(error) = self else {
            return None;
        };
        if let Rel::EffectClosed { effect } = error.as_ref() {
            return Some(*effect);
        }
        None
    }

    /// The [`HomeId`] found in storage on a `STORE_FOREIGN_HOME` refusal.
    pub fn foreign_home(&self) -> Option<HomeId> {
        if let Self::Store(error) = self {
            return foreign(error);
        }
        let Self::Relational(error) = self else {
            return None;
        };
        if let Rel::Store(error) = error.as_ref() {
            return foreign(error);
        }
        None
    }
}

fn foreign(error: &worth_store::Error) -> Option<HomeId> {
    if let worth_store::Error::ForeignHome { found, .. } = error {
        return Some(*found);
    }
    None
}

fn gate_of(error: &Rel) -> Option<GateId> {
    if let Rel::GateRefused { gate, .. } = error {
        return Some(*gate);
    }
    if let Rel::Stage { cause, .. } = error {
        return gate_of(cause);
    }
    None
}

/// Why a cursor handed back to the home was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CursorRefusal {
    /// The bytes are not a cursor this home's encoding produces.
    Malformed,
    /// The authentication tag does not match: the cursor was forged or
    /// altered after it was issued.
    Forged,
    /// The cursor was issued for another home, branch, query, parameters,
    /// filter or order.
    Foreign,
}
