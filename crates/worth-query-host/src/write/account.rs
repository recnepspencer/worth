//! The account a front-door commit carries: the principal it was made for,
//! the home's clock and the summary its writes gave it, written into the
//! commit itself through [`Tx::note`], so it lands, syncs and rewinds with
//! the commit and two commits racing for one head never contend over it.
//! A commit the spine builds (a merge, pick, revert or adoption) is
//! settled here before it publishes: invariants first, then its account.

use worth_id::EntityId;
use worth_relational::{CommitMeta, Tx};

use crate::home::Core;
use crate::Error;

/// Notes the account of the commit `tx` makes for `actor`.
pub(crate) fn note(
    core: &Core,
    tx: &mut Tx,
    actor: EntityId,
    summary: Option<String>,
) -> Result<(), Error> {
    let meta = CommitMeta {
        actor,
        at: core.now()?,
        summary: summary.unwrap_or_default(),
    };
    Ok(tx.note(meta)?)
}

/// Settles the commit a spine operation makes, inside it and before it
/// publishes: every declared invariant is decided over the rows it
/// leaves (G7), then its account is noted. A front-door refusal is kept
/// in `refusal` for the caller to answer as it is, and the spine is told
/// only that the operation was refused.
pub(crate) fn settle_movement(
    core: &Core,
    tx: &mut worth_relational::Tx,
    actor: EntityId,
    refusal: &mut Option<Error>,
) -> Result<(), worth_relational::Error> {
    let settled = super::check_moved(core, tx).and_then(|()| note(core, tx, actor, None));
    settled.map_err(|refused| match refused {
        Error::Relational(spine) => *spine,
        other => {
            *refusal = Some(other);
            worth_relational::Error::Schema("a declared invariant refused the movement")
        }
    })
}
