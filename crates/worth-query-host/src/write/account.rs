//! Commit accounts use the same trusted Home clock for actions and movements.
use worth_id::EntityId;
use worth_relational::{CommitMeta, Tx};

use crate::home::Core;
/// Notes the account of the commit `tx` makes for `actor`.
pub(crate) fn note(
    core: &Core,
    tx: &mut Tx,
    actor: EntityId,
    summary: Option<String>,
) -> Result<(), worth_relational::Error> {
    tx.note(CommitMeta::new(
        actor,
        core.rel.clock()?,
        summary.unwrap_or_default(),
    ))
}
