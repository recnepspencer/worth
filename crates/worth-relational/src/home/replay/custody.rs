//! External work that may have escaped cannot be undone.
use crate::commit::DbRoot;
use crate::effects::effect_key;
use crate::git::CommitNode;
use crate::{EffectRecord, Error};
use worth_merge::{check_effect_rewind, CustodyVerdict};

/// Refuses replaying `node` when the custody gate refuses one of its
/// effects: a revert never takes back an effect that may have been sent;
/// replaying a commit forward is always admitted.
pub(in crate::home) fn custody_admits(
    root: &DbRoot,
    node: &CommitNode,
    reverting: bool,
) -> Result<(), Error> {
    for effect in &node.effects {
        let Some(row) = root.home_rows.get(&effect_key(*effect))? else {
            continue;
        };
        let record = EffectRecord::decode(row.cell())?;
        match check_effect_rewind(reverting, record.state.was_sent()) {
            CustodyVerdict::Admitted => {}
            CustodyVerdict::ExternalEffectCannotRewind => {
                return Err(Error::ExternalEffectCannotRewind {
                    commit: node.id,
                    effect: record.id,
                })
            }
        }
    }
    Ok(())
}
