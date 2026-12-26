//! The placements a branch movement touches. Source reads and approvals
//! cover all of them. Target writes retain each endpoint's role, even
//! when the same row is also edited or linked by a different relation.

use super::merge_inputs::MergeInputs;
use crate::Error;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};
use worth_authz::{Ability, Rights, RowRef};
use worth_relational::{
    directory_key, is_lineage_row, ClusterSpec, CommitWrite, Destination, Draft, Edge,
    MergeConflict, NameHolder, Record, RowKey, RowRead, RowSpace, Schema, StoredCell, Tx,
};

/// Cleanup is established on the source's own change. The target may
/// already have dropped the edge, but a resolution that restores it or
/// transfers the name must still pass normal authorization.
pub(crate) struct Changes<'a> {
    bases: &'a [RowSpace],
    source: &'a RowSpace,
    landing: Option<&'a Draft>,
}
impl<'a> Changes<'a> {
    pub(crate) fn between([before, after]: [&'a RowSpace; 2]) -> Self {
        Self::from_bases(std::slice::from_ref(before), after)
    }
    pub(crate) fn from_bases(bases: &'a [RowSpace], source: &'a RowSpace) -> Self {
        Self {
            bases,
            source,
            landing: None,
        }
    }
    pub(crate) fn merging(inputs: &'a MergeInputs, landing: Option<&'a Draft>) -> Self {
        Self {
            bases: &inputs.bases,
            source: &inputs.source,
            landing,
        }
    }
    /// A row disappears with a contributor only if both leave the source
    /// and the landing. An explicit deletion with intact witnesses is a write.
    pub(crate) fn retired(&self, schema: &Schema, key: &RowKey) -> Result<bool, Error> {
        let row = key.entity();
        if !schema.authored_witnesses(row.table())
            || !(key.bundled() || *key == directory_key(row))
            || self.source.placement(row)?.is_some()
        {
            return Ok(false);
        }
        if let Some(draft) = self.landing
            && draft.peek(&directory_key(row))?.is_some()
        {
            return Ok(false);
        }
        let mut removed = false;
        for base in self.bases {
            let Some((_, witnesses)) = base.witnessed_action(row)? else {
                continue;
            };
            let mut departed = false;
            for witness in witnesses {
                if self.source.placement(witness)?.is_none()
                    && base.placement(witness)?.is_some()
                    && match self.landing {
                        Some(draft) => draft.peek(&directory_key(witness))?.is_none(),
                        None => true,
                    }
                {
                    departed = true;
                    break;
                }
            }
            if !departed {
                return Ok(false);
            }
            removed = true;
        }
        Ok(removed)
    }
    fn cleanup(&self, schema: &Schema, key: &RowKey) -> Result<bool, Error> {
        if !is_lineage_row(key) && Edge::from_row_or_name(key).is_none() {
            return Ok(false);
        }
        let mut removed = false;
        for base in self.bases {
            // A criss-cross merge takes the union of diffs from all bases.
            // Each changed version must independently qualify as cleanup.
            if self.bases.len() > 1 && base.row(key)? == self.source.row(key)? {
                continue;
            }
            let Some(edge) = Destination::Snapshot(self.source).detached(schema, base, key)? else {
                return Ok(false);
            };
            if let Some(rows) = self.landing
                && Destination::Candidate(rows).detached(schema, base, key)? != Some(edge)
            {
                return Ok(false);
            }
            removed = true;
        }
        Ok(removed)
    }
    /// Only authorization omits automatic cleanup. The merge still
    /// applies the full delta and checks its referential integrity.
    pub(crate) fn authority_keys<'k>(
        &self,
        schema: &Schema,
        keys: &'k BTreeSet<RowKey>,
    ) -> Result<Cow<'k, BTreeSet<RowKey>>, Error> {
        let mut judged = Cow::Borrowed(keys);
        for key in keys {
            if schema.emitted_row(key) || self.retired(schema, key)? || self.cleanup(schema, key)? {
                judged.to_mut().remove(key);
            }
        }
        Ok(judged)
    }
}
impl MergeInputs {
    /// A target-only row may take the merge clock without changing value.
    /// Source writes and explicit decisions always require admission.
    pub(crate) fn landing_keys(
        &self,
        tx: &Tx,
    ) -> Result<(BTreeSet<RowKey>, Vec<(RowKey, Option<StoredCell>)>), Error> {
        let mut written = self.source_keys.clone();
        let mut restamped = Vec::new();
        for key in tx.schema().admission_keys(tx.branch_draft())? {
            if !self.source_keys.contains(&key)
                && self.keys.contains(&key)
                && !tx.decided(&key)
                && let Some(before) = tx.branch_draft().base().get(&key)?
                && tx.branch_draft().peek(&key)?.as_ref() == Some(before.cell())
            {
                restamped.push((key, Some(before.cell().clone())));
            } else {
                written.insert(key);
            }
        }
        Ok((written, restamped))
    }
    /// The keys a merge that did not come out clean tells of only to an actor admitted to every
    /// one (S8): each key it lands and each conflicting one, or, when `merged` broke off, each
    /// key it would have written but those it only restamps.
    pub(crate) fn told_keys(
        &self,
        tx: &Tx,
        merged: &Result<Vec<MergeConflict>, Error>,
    ) -> Result<BTreeSet<RowKey>, Error> {
        let (mut told, restamped) = self.landing_keys(tx)?;
        match merged {
            Ok(conflicts) => told.extend(conflicts.iter().map(MergeConflict::row_key)),
            Err(_) => {
                told.extend(&self.keys);
                for (key, _) in restamped {
                    told.remove(&key);
                }
            }
        }
        Ok(told)
    }
    /// Attempts every removal of an adopted gesture that the parent made
    /// too. Nothing is left to delete, but it stays the actor's own write
    /// for seal to judge. Automatic cleanup is no write of theirs.
    pub(super) fn attempt_removals(&self, tx: &mut Tx) -> Result<(), Error> {
        let changes = Changes::merging(self, Some(tx.branch_draft()));
        let mut removed = Vec::new();
        for key in changes
            .authority_keys(tx.schema(), &self.source_keys)?
            .iter()
        {
            if self.source.get(key)?.is_none()
                && tx.branch_draft().base().get(key)?.is_none()
                && tx.branch_draft().peek(key)?.is_none()
                && tx.schema().needs_admission(key, false)?
            {
                removed.push(*key);
            }
        }
        for key in removed {
            tx.edit_draft().delete(key)?;
        }
        Ok(())
    }
    pub(crate) fn touched(
        &self,
        schema: &Schema,
        keys: &BTreeSet<RowKey>,
        head: &RowSpace,
        landing: Option<&Draft>,
    ) -> Result<Vec<RowRef>, Error> {
        let judged = Changes::merging(self, landing).authority_keys(schema, keys)?;
        touched_rows(&judged, [head, &self.source])
    }
}

/// Gives the rows a replayed merge only restamped the clock of the merge
/// that applies it again. They are the target's, whatever it made of them
/// since, so they are stamped as they stand and none that is gone returns.
pub(super) fn restamp_again(
    tx: &mut Tx,
    replayed: &[CommitWrite],
    written: &BTreeSet<RowKey>,
) -> Result<Vec<(RowKey, Option<StoredCell>)>, Error> {
    let mut restamped = Vec::new();
    for CommitWrite { key, .. } in replayed.iter().filter(|write| write.restamped) {
        let standing = tx.edit_draft().get_committed(key)?;
        if let Some(cell) = &standing
            && !written.contains(key)
            && tx.branch_draft().peek(key)? == standing
        {
            tx.edit_draft().restamp(*key, cell.clone())?;
            restamped.push((*key, standing));
        }
    }
    Ok(restamped)
}

/// Even a note writing the target's existing value is an attempted write.
pub(super) fn note_landing(
    tx: &mut Tx,
    note: Option<&mut dyn FnMut(&mut Tx) -> Result<(), Error>>,
    restamped: &mut Vec<(RowKey, Option<StoredCell>)>,
) -> Result<(), Error> {
    if let Some(note) = note {
        tx.edit_draft().begin_stage();
        note(tx)?;
        let attempted = tx.edit_draft().end_stage();
        restamped.retain(|(key, _)| !attempted.contains_key(key));
    }
    Ok(())
}

pub(crate) fn touched_rows<const N: usize>(
    keys: &BTreeSet<RowKey>,
    sides: [&RowSpace; N],
) -> Result<Vec<RowRef>, Error> {
    let mut rows = BTreeSet::new();
    visit(keys, sides, |row, _, _| {
        rows.insert(row);
    })?;
    Ok(rows.into_iter().collect())
}
#[derive(Clone, Default, Debug)]
pub(crate) struct Writes {
    pub(crate) required: BTreeMap<RowRef, Rights>,
}
impl Writes {
    pub(crate) fn landing(
        tx: &Tx,
        inputs: &MergeInputs,
        keys: &BTreeSet<RowKey>,
    ) -> Result<Self, Error> {
        let changes = Changes::merging(inputs, Some(tx.branch_draft()));
        let judged = changes.authority_keys(tx.schema(), keys)?;
        Self::merging(
            tx.schema(),
            &judged,
            [tx.branch_draft().base(), &inputs.source],
        )
    }
    pub(super) fn merging(
        schema: &Schema,
        keys: &BTreeSet<RowKey>,
        sides: [&RowSpace; 2],
    ) -> Result<Self, Error> {
        let mut writes = Self::default();
        writes.include(schema, keys, sides)?;
        // Source admission alone does not disclose the target balance.
        for (row, rights) in &mut writes.required {
            if schema.protects_group(row.entity().table()) {
                *rights = rights.with(Ability::Read);
            }
        }
        Ok(writes)
    }
    pub(crate) fn include(
        &mut self,
        schema: &Schema,
        keys: &BTreeSet<RowKey>,
        sides: [&RowSpace; 2],
    ) -> Result<(), Error> {
        let mut actions = BTreeSet::new();
        visit(keys, sides, |row, target, holder| {
            if schema.authored_witnesses(row.entity().table()) {
                actions.insert(row.entity());
                return;
            }
            let ability =
                target.and_then(|kind| schema.relation(kind).ok()?.required_target_ability());
            let needed = self.required.entry(row).or_insert(Rights::NONE);
            *needed = needed.with(ability.unwrap_or(Ability::Write));
            if holder || ability.is_some() {
                *needed = needed.with(Ability::Read);
            }
        })?;
        for row in actions {
            for side in sides {
                if let Some((subject, witnesses)) = side.witnessed_action(row)? {
                    for witness in witnesses {
                        for placement in sides {
                            if let Some(at) = placement.placement(witness)? {
                                let at = RowRef::new(witness, at.scope);
                                let rights = self.required.entry(at).or_insert(Rights::NONE);
                                *rights = rights.with(Ability::Read);
                                if subject == witness {
                                    *rights = rights.with(Ability::Write);
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
    pub(super) fn touched(&self) -> Vec<RowRef> {
        self.required.keys().copied().collect()
    }
}

/// Visit each placement with its relation kind when it is the target,
/// including last known placements of retired names. Each half alone
/// identifies both endpoints, in opposite key order.
fn visit<const N: usize>(
    keys: &BTreeSet<RowKey>,
    sides: [&RowSpace; N],
    mut touch: impl FnMut(RowRef, Option<u32>, bool),
) -> Result<(), Error> {
    for key in keys {
        if is_lineage_row(key) {
            for side in sides {
                if let Some(row) = side.get(key)? {
                    let record = Record::decode(row.cell())?;
                    for (position, row) in record.holder_rows().enumerate() {
                        let target = match record.state.holder() {
                            NameHolder::Relation(edge) => {
                                (position == 1).then_some(edge.relation())
                            }
                            NameHolder::Entity(_) | NameHolder::Group => None,
                        };
                        touch(row, target, true);
                    }
                }
            }
            continue;
        }
        let endpoints = ClusterSpec::of(key)?.endpoints.of(key);
        // A self-link still needs both roles, so use key order, not ID equality.
        let incoming = key.cluster() == worth_relational::SystemCluster::RelationIn.id();
        let target_position = if incoming { 0 } else { 1 };
        for (position, entity) in endpoints.into_iter().enumerate() {
            let Some(entity) = entity else {
                continue;
            };
            let target = if position == target_position {
                Edge::from_row_or_name(key).map(|edge| edge.kind)
            } else {
                None
            };
            for side in sides {
                if let Some(at) = side.placement(entity)? {
                    touch(RowRef::new(entity, at.scope), target, false);
                }
            }
        }
    }
    Ok(())
}
