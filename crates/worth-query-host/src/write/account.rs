//! The account a front-door commit carries: the principal it was made for,
//! the home's clock and the summary its writes gave it, written into the
//! commit itself through [`Tx::note`], so it lands, syncs and rewinds with
//! the commit and two commits racing for one head never contend over it.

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
