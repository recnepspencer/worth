//! Settled rows found again from their witnesses. A settled row does not
//! change when a witness moves or its access does, but who may read it can,
//! so every search for changed visibility goes on through the reverse
//! records.

use std::collections::BTreeSet;

use worth_id::EntityId;

use super::diff_scope::affected_entities;
use super::posture::relation_bound;
use super::ReadView;
use crate::rows::{directory_key, settled_from, RowChange, RowDiffed, RowKey, RowSpace};
use crate::schema::Schema;
use crate::Error;

impl Schema {
    /// Whether an answer on these rows is judged again row by row when it is
    /// released: relation edges and witnesses both move without a grant.
    pub(super) fn rechecks_rows(&self) -> bool {
        relation_bound(self.policy()) || self.has_witnessed_rows()
    }

    /// Every row settled from one of `witnesses` on either of `sides`. A
    /// schema that settles none costs nothing.
    pub fn settled_from(
        &self,
        witnesses: impl IntoIterator<Item = EntityId>,
        sides: [&RowSpace; 2],
    ) -> Result<BTreeSet<EntityId>, Error> {
        let mut settled = BTreeSet::new();
        if !self.has_witnessed_rows() {
            return Ok(settled);
        }
        for witness in witnesses {
            for rows in sides {
                rows.scan(&settled_from(witness), |key, _| {
                    settled.insert(key.item());
                })?;
            }
        }
        Ok(settled)
    }

    /// The rows that stand on both `sides` of a commit while a witness
    /// moved in `changes`, each told as a directory change that changes
    /// nothing: who may read the row has to be judged again.
    pub fn regrounded(
        &self,
        changes: &[RowChange],
        [old, new]: [&RowSpace; 2],
    ) -> Result<Vec<RowChange>, Error> {
        let moved = (changes.iter()).filter(|change| {
            change.key == directory_key(change.key.entity())
                && change.before.is_some()
                && change.after.is_some()
        });
        let settled = self.settled_from(moved.map(|change| change.key.entity()), [old, new])?;
        let mut regrounded = Vec::new();
        for row in settled {
            let key = directory_key(row);
            if let (Some(before), Some(after)) = (old.get(&key)?, new.get(&key)?) {
                regrounded.push(RowChange {
                    key,
                    before: Some(before),
                    after: Some(after.cell().clone()),
                    phase: crate::rows::OUTPUTS,
                });
            }
        }
        Ok(regrounded)
    }
}

impl ReadView {
    /// This view as its commit read while it was the head. The fence of a
    /// later head hides a settled row whose witness has left since, so a
    /// diff could not name the row to a reader still holding it. It names
    /// rows only: nothing read through it may be handed over. `None` when
    /// the schema settles none, so nothing is hidden that way.
    pub(super) fn as_then_read(&self) -> Option<Self> {
        self.schema.has_witnessed_rows().then(|| Self {
            head: self.selected.clone(),
            access: None,
            observed: None,
            ..self.share()
        })
    }
}

/// [`affected_entities`], with the rows settled from them.
pub(super) fn affected_rows(
    view: &ReadView,
    from: &ReadView,
    rows: &[RowDiffed],
    same_filter: bool,
) -> Result<Option<BTreeSet<EntityId>>, Error> {
    let Some(mut affected) = affected_entities(view, from, rows, same_filter)? else {
        return Ok(None);
    };
    let settled =
        (view.schema).settled_from(affected.iter().copied(), [from.rows(), view.rows()])?;
    affected.extend(settled);
    Ok(Some(affected))
}

/// `keys` with the placement of every row settled from an entity they move.
pub(super) fn with_settled(
    schema: &Schema,
    keys: &BTreeSet<RowKey>,
    sides: [&RowSpace; 2],
) -> Result<BTreeSet<RowKey>, Error> {
    let moved = keys
        .iter()
        .filter(|key| **key == directory_key(key.entity()));
    let settled = schema.settled_from(moved.map(RowKey::entity), sides)?;
    Ok(keys
        .iter()
        .copied()
        .chain(settled.into_iter().map(directory_key))
        .collect())
}
