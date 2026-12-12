//! What kind of refusal an [`Error`] is, for a consumer to act on without
//! reading its text: the kind its owner's spec row states, so the code and
//! the kind of a refusal never disagree. A gate refusal also names the
//! gate and may disclose a static rule tag through its spec.

use worth_authz::GateId;
use worth_id::RefusalKind;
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
