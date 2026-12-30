//! Compare the immutable inputs of a disclosed question across a repair.
//! A value alone cannot distinguish a keyed row deleted and recreated.
//! A stamp alone cannot distinguish concurrent values at the same clock.
use super::ReadView;
use crate::git::{ConflictKind, MergeConflict};
use crate::naming::{is_lineage_row, lineage_key, Record};
use crate::rows::{
    aspect_key, directory_key, ClusterSpec, DerivedDispute, RowKey, RowSpace, PRESENCE,
};
use crate::Error;
use std::collections::BTreeSet;
use worth_id::{CommitId, EntityId};

impl ReadView {
    /// Compare one side of a row decision, including its incarnation.
    /// A placement or delete/edit choice settles the complete bundle.
    pub fn same_merge_row(&self, prior: CommitId, conflict: &MergeConflict) -> Result<bool, Error> {
        let before = &self.root.commit(prior)?.snapshot.rows;
        let now = self.rows();
        let key = conflict.row_key();
        if is_lineage_row(&key) {
            return same_lineage(before, now, key);
        }
        if before.get(&key)? != now.get(&key)? {
            return Ok(false);
        }
        let entity = conflict.entity();
        if conflict.edited_side().is_some() || conflict.kind() == ConflictKind::PlacementConflict {
            return same_bundle(before, now, entity);
        }
        // An unchanged field can still refer to a rekeyed or renewed
        // holder. Compare that side's own opening incarnation as well.
        if key.bundled()
            && self
                .schema
                .links(entity.table())
                .iter()
                .any(|(_, aspect, _)| *aspect == key.aspect())
            && let Some(cell) = now.get(&key)?
            && let Some(id) = crate::rows::named(cell.cell())
        {
            let old = crate::constraints::occupant(
                &self.schema,
                &mut crate::rows::Draft::new(before.clone()),
                id,
            )?;
            let next = crate::constraints::occupant(
                &self.schema,
                &mut crate::rows::Draft::new(now.clone()),
                id,
            )?;
            let origin = crate::rows::source_record(id);
            if !crate::kernel::carry_reference(
                old.is_some_and(|prior| {
                    crate::kernel::same_life(prior.compare(next.as_ref()), None)
                }),
                before.get(&directory_key(id))? == now.get(&directory_key(id))?,
                before.get(&origin)? == now.get(&origin)?,
            ) {
                return Ok(false);
            }
        }
        for endpoint in ClusterSpec::of(&key)?
            .endpoints
            .of(&key)
            .into_iter()
            .flatten()
        {
            let directory = directory_key(endpoint);
            if before.get(&directory)? != now.get(&directory)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// A producer's alternatives are authored rows. The same ordered edge
    /// can still be proposed after either rule has been edited.
    pub fn same_derived_inputs(
        &self,
        prior: CommitId,
        dispute: &DerivedDispute,
    ) -> Result<bool, Error> {
        let before = &self.root.commit(prior)?.snapshot.rows;
        let directory = directory_key(dispute.subject);
        if before.get(&directory)? != self.rows().get(&directory)? {
            return Ok(false);
        }
        for entity in dispute.rows {
            if !same_bundle(before, self.rows(), entity)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

fn same_bundle(before: &RowSpace, now: &RowSpace, entity: EntityId) -> Result<bool, Error> {
    let directory = directory_key(entity);
    if before.get(&directory)? != now.get(&directory)? {
        return Ok(false);
    }
    let Some(at) = now.placement(entity)? else {
        return Ok(true);
    };
    let key = aspect_key(at, entity, PRESENCE);
    Ok(before.bundle(&key)? == now.bundle(&key)?)
}

// A split choice selects an entire subtree. A changed descendant can
// leave the root record and its immediate successors untouched.
fn same_lineage(before: &RowSpace, now: &RowSpace, root: RowKey) -> Result<bool, Error> {
    let mut seen = BTreeSet::new();
    let mut pending = vec![root];
    while let Some(key) = pending.pop() {
        if !seen.insert(key) {
            continue;
        }
        let current = now.get(&key)?;
        if before.get(&key)? != current {
            return Ok(false);
        }
        if let Some(row) = current {
            let record = Record::decode(row.cell())?;
            pending.extend(record.successors.into_iter().map(lineage_key));
        }
    }
    Ok(true)
}
