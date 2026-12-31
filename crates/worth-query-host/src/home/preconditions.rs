//! Transaction preconditions checked on a row stamp, deadline, principal, or grant.

use worth_authz::{GrantTarget, PurposeId};
use worth_id::{EntityId, Stamp};
use worth_query_decl::Timestamp;

/// A transaction precondition checked inside `Draft::require` or `GovernanceTx::require`.
#[derive(Clone, Copy, Debug)]
pub enum Precondition {
    /// Commits only if row `entity`'s newest stamp is still `stamp`.
    Stamp {
        entity: EntityId,
        stamp: Option<Stamp>,
    },
    /// Refuses with `Error::lease_changed()` once `deadline` has passed, now
    /// and again when the commit seals.
    Before(Timestamp),
    /// Refuses unless `principal` is active as committed when the attempt began.
    PrincipalActive(EntityId),
    /// Refuses unless `grant` on `target`, held by `subject`, stands now for
    /// `purpose`, and again if it lapses before the commit seals.
    GrantStands {
        subject: EntityId,
        target: GrantTarget,
        grant: EntityId,
        purpose: Option<PurposeId>,
    },
}
