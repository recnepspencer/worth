//! Settled rows found again from their witnesses. A settled row does not
//! change when a witness moves or its access does, but who may read it can,
//! so every search for changed visibility goes on through the reverse
//! records.

use std::collections::BTreeSet;

use crate::kernel::{current_answer_unique_and_disclosed, AnswerChoice};
use std::sync::atomic::Ordering;
use worth_id::{EntityId, TableId};

use super::diff_scope::{affected_entities, cap_for, reached};
use super::posture::relation_bound;
use super::{ClassOwner, ReadView};
use crate::rows::{
    directory_key, settled_from, witness_list, RowChange, RowDiffed, RowKey, RowSpace, Scope,
    SystemCluster,
};
use crate::schema::{EdgeDirection, Schema};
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
    /// Physical work for operators. Counts include undisclosed candidates.
    pub fn lookup_work(&self) -> (u64, u64) {
        (
            self.witness_postings.load(Ordering::Relaxed),
            self.table_scans.load(Ordering::Relaxed),
        )
    }

    fn answer_postings(&self, subject: EntityId, table: TableId) -> Result<Vec<EntityId>, Error> {
        let mut rows = Vec::new();
        self.rows().scan(&settled_from(subject), |key, _| {
            self.witness_postings.fetch_add(1, Ordering::Relaxed);
            if key.item().table() == table {
                rows.push(key.item());
            }
        })?;
        Ok(rows)
    }

    /// Compare even an empty prefix. Incidental postings are harmless
    /// over-invalidation, never permission to disclose the posted row.
    pub fn same_answers(
        &self,
        old: &Self,
        subject: EntityId,
        table: TableId,
    ) -> Result<bool, Error> {
        let rows = self.answer_postings(subject, table)?;
        if rows != old.answer_postings(subject, table)? {
            return Ok(false);
        }
        for row in rows {
            if self.stamp(row)? != old.stamp(row)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// A posting may name a mere operand. Require the typed subject and
    /// immutable header, and let the host check every recorded witness.
    /// Compare ask bases, never the last supply or restamp. Only the
    /// unique newest disclosed ask will undergo a standing walk.
    pub fn latest_answer<T, E: From<Error>>(
        &self,
        subject: EntityId,
        table: TableId,
        mut disclose: impl FnMut(EntityId) -> Result<Option<(worth_id::CommitId, T)>, E>,
    ) -> Result<Option<(EntityId, T)>, E> {
        let aspect = self
            .schema
            .answer_subject(table)
            .ok_or(Error::Schema("expected answer table"))?;
        let mut newest = 0;
        let mut candidate = None;
        for row in self.answer_postings(subject, table)? {
            let Some((header, _)) = self.rows().witnessed_action(row)? else {
                continue;
            };
            let typed = self.get(row, aspect)?.is_some_and(|r| {
                matches!(r.field(0).and_then(|f| f.value()), Some(worth_value::Value::Entity(id)) if *id == subject)
            });
            let opened = if typed { disclose(row)? } else { None };
            let rank = match &opened {
                Some((basis, _)) => self.root.commit(*basis)?.generation.saturating_add(1),
                None => 0,
            };
            match current_answer_unique_and_disclosed(
                u128::from_le_bytes(subject.to_le_bytes()),
                u128::from_le_bytes(header.to_le_bytes()),
                opened.is_some(),
                newest,
                rank,
            ) {
                AnswerChoice::Skip => (),
                AnswerChoice::Tie => candidate = None,
                AnswerChoice::Judge => {
                    newest = rank;
                    candidate = opened.map(|(_, value)| (row, value));
                }
            }
        }
        Ok(candidate)
    }

    /// This view as its commit read while it was the head. The fence of a
    /// later head hides a settled row whose witness has left since, so a
    /// diff could not name the row to a reader still holding it. It names
    /// rows only: nothing read through it may be handed over. `None` when
    /// the schema settles none, so nothing is hidden that way.
    pub(super) fn as_then_read(&self) -> Option<Self> {
        self.schema.has_witnessed_rows().then(|| Self {
            head: self.selected.commit().clone(),
            access: None,
            observed: None,
            ..self.share()
        })
    }

    /// [`Self::class_owners`] as this commit read while it was the head.
    pub fn class_owners_then(
        &self,
        entities: &[EntityId],
    ) -> Result<Vec<Option<ClassOwner>>, Error> {
        let then = self.as_then_read();
        then.as_ref().unwrap_or(self).class_owners(entities)
    }

    /// [`Self::adjacent_many`] as this commit read while it was the head.
    pub fn adjacent_many_then(
        &self,
        route: (u32, EdgeDirection),
        sources: &[EntityId],
        rows: usize,
    ) -> Result<(Vec<(EntityId, EntityId)>, bool), Error> {
        let then = self.as_then_read();
        then.as_ref()
            .unwrap_or(self)
            .adjacent_many(route, sources, rows)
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

/// `keys` with the placement of every settled row whose readers their
/// change could decide.
pub(super) fn with_settled(
    schema: &Schema,
    mut keys: BTreeSet<RowKey>,
    sides: [&RowSpace; 2],
) -> Result<BTreeSet<RowKey>, Error> {
    if !schema.has_witnessed_rows() {
        return Ok(keys);
    }
    let [old, new] = sides;
    let settled = match reached(schema.policy(), (old, new), &keys, cap_for((old, new)))? {
        Some(witnesses) => schema.settled_from(witnesses, sides)?,
        None => every_settled(sides)?,
    };
    keys.extend(settled.into_iter().map(directory_key));
    Ok(keys)
}

fn every_settled(sides: [&RowSpace; 2]) -> Result<BTreeSet<EntityId>, Error> {
    let mut settled = BTreeSet::new();
    let witnesses = RowKey::cluster_range(Scope::Branch, SystemCluster::Witnesses.id());
    for rows in sides {
        rows.scan(&witnesses, |key, _| {
            if *key == witness_list(key.entity()) {
                settled.insert(key.entity());
            }
        })?;
    }
    Ok(settled)
}
