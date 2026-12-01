//! Both heads and what they are compared with, opened as records.
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use worth_relational::facade::identity::{EntityId, RelationId};

use super::correspondence::Correspondence;
use super::draft::Fate;
use super::entities::EntitySides;
use super::intents::Birth;
use super::patch_edge::PatchEdge;
use super::records::{CommitRecords, EntityState, RelationState};
use super::regions::TouchedRecords;
use super::relations::RelationSides;
use super::removals::{SharedBirths, SideHistory};
use super::WorthQueryBranchMergeDenial as Denial;

/// A merge compares the target with the source against every base. A patch
/// compares it with what the edge leads to against what it leads from.
pub(super) struct OpenedSides<'a, 'records> {
    pub(super) target: CommitRecords<'records>,
    pub(super) source: Rc<CommitRecords<'records>>,
    pub(super) bases: Vec<Rc<CommitRecords<'records>>>,
    pub(super) merge_bases: Vec<Rc<CommitRecords<'records>>>,
    pub(super) correspondence: Correspondence,
    pub(super) target_history: SideHistory<'a, 'records>,
    pub(super) shared_births: SharedBirths<'a>,
    pub(super) source_history: SideHistory<'a, 'records>,
    pub(super) patch: Option<PatchEdge<'a>>,
    /// What the edge touched. Nothing else of a patch changes the target.
    pub(super) patched: TouchedRecords,
}

impl OpenedSides<'_, '_> {
    /// Whether the merged records hold this one.
    pub(super) fn survives(
        &self,
        fates: &BTreeMap<EntityId, Fate>,
        id: EntityId,
    ) -> Result<bool, Denial> {
        Ok(match fates.get(&id) {
            Some(Fate::Created | Fate::Restored) => true,
            Some(Fate::Deleted) => false,
            None => self.target.entity(id)?.is_some(),
        })
    }

    /// Whether a value that names this record still names it. A restored record
    /// has an identity no value written with it can hold.
    pub(super) fn named_by_value(
        &self,
        fates: &BTreeMap<EntityId, Fate>,
        id: EntityId,
    ) -> Result<bool, Denial> {
        match fates.get(&id) {
            Some(Fate::Restored) => Ok(false),
            _ => self.survives(fates, id),
        }
    }

    /// A record as the target names it, wherever it is still held.
    pub(super) fn any_entity(&self, id: EntityId) -> Result<Option<EntityState>, Denial> {
        let in_source = self.correspondence.in_source(id);
        for (records, id) in [(&self.target, id), (&*self.source, in_source)] {
            if let Some(held) = records.entity(id)? {
                return Ok(Some(held));
            }
        }
        for base in &self.bases {
            for id in [id, in_source] {
                if let Some(held) = base.entity(id)? {
                    return Ok(Some(held));
                }
            }
        }
        Ok(None)
    }

    /// Every touched record once, by the target's name for it.
    pub(super) fn subjects(&self, touched: &TouchedRecords) -> BTreeSet<EntityId> {
        let named = |id: &EntityId| self.correspondence.in_target(*id);
        touched.entities.iter().map(named).collect()
    }

    pub(super) fn entity_sides(
        &self,
        target_id: EntityId,
        named_origin: bool,
    ) -> Result<EntitySides, Denial> {
        let correspondence = &self.correspondence;
        let source_id = correspondence.in_source(target_id);
        let in_target = |state: EntityState| state.renaming(|id| correspondence.in_target(id));
        let mut bases = Vec::with_capacity(self.bases.len());
        for base in &self.bases {
            let held = match base.entity(target_id)? {
                None if source_id != target_id => base.entity(source_id)?,
                held => held,
            };
            bases.push(held.map(in_target));
        }
        let target = self.target.entity(target_id)?;
        let source = self.source.entity(source_id)?.map(in_target);
        let absent = (target.is_none(), source.is_none());
        if named_origin
            && self.patch.is_none()
            && absent == (false, false)
            && target != source
            && bases.iter().any(Option::is_none)
            && let Some(born) = self
                .shared_births
                .entity(self.source_history.history, target_id)?
        {
            accept(&mut bases, &born);
        }
        if bases.iter().any(Option::is_none)
            && let Some(held) = self.removed_by_one(
                absent,
                |target| target.removed(target_id),
                |source| Ok(source.removed(source_id)?.map(in_target)),
            )?
        {
            accept(&mut bases, &held);
        }
        Ok(EntitySides {
            birth: self.birth(absent, || self.target_history.removed(target_id))?,
            target_id,
            source_id,
            target,
            source,
            bases,
        })
    }

    /// One relation, with its endpoints as the target names them.
    pub(super) fn relation_sides(&self, id: RelationId) -> Result<RelationSides, Denial> {
        let in_target =
            |state: RelationState| state.renaming(|id| self.correspondence.in_target(id));
        let mut bases = Vec::with_capacity(self.bases.len());
        for base in &self.bases {
            bases.push(base.relation(id)?.map(in_target));
        }
        let target = self.target.relation(id)?;
        let source = self.source.relation(id)?.map(in_target);
        let absent = (target.is_none(), source.is_none());
        if bases.iter().any(Option::is_none)
            && let Some(held) = self.removed_by_one(
                absent,
                |target| target.removed_relation(id),
                |source| Ok(source.removed_relation(id)?.map(in_target)),
            )?
        {
            accept(&mut bases, &held);
        }
        let removed = || self.target_history.removed_relation(id);
        Ok(RelationSides {
            birth: self.birth(absent, removed)?,
            seen: self.seen(id, target.is_some())?,
            patched: self.patched.relations.contains(&id),
            target,
            source,
            bases,
        })
    }

    /// What one side of a merge removed and the other still holds, as it was when
    /// it was removed. Where no base held it, that side had it from a pick, and its
    /// removal is of what it picked.
    fn removed_by_one<State>(
        &self,
        (target_absent, source_absent): (bool, bool),
        of_target: impl FnOnce(&SideHistory<'_, '_>) -> Result<Option<State>, Denial>,
        of_source: impl FnOnce(&SideHistory<'_, '_>) -> Result<Option<State>, Denial>,
    ) -> Result<Option<State>, Denial> {
        match (self.patch, target_absent, source_absent) {
            (None, true, false) => of_target(&self.target_history),
            (None, false, true) => of_source(&self.source_history),
            _ => Ok(None),
        }
    }

    /// How the target would create what only the other side holds.
    fn birth<State>(
        &self,
        absent: (bool, bool),
        removed: impl FnOnce() -> Result<Option<State>, Denial>,
    ) -> Result<Birth, Denial> {
        let Some(edge) = self.patch.filter(|_| absent == (true, false)) else {
            return Ok(Birth::Carried);
        };
        Ok(match edge.renames_births() || removed()?.is_some() {
            true => Birth::Fresh,
            false => Birth::Carried,
        })
    }

    /// Whether the target holds a relation or once did. Only a patch asks.
    fn seen(&self, id: RelationId, held: bool) -> Result<bool, Denial> {
        if held || self.patch.is_none() {
            return Ok(held);
        }
        for base in &self.merge_bases {
            if base.relation(id)?.is_some() {
                return Ok(true);
            }
        }
        Ok(self.target_history.removed_relation(id)?.is_some())
    }
}

/// A base that did not hold a record takes what was picked of it.
fn accept<State: Clone>(bases: &mut [Option<State>], picked: &State) {
    for base in bases.iter_mut().filter(|base| base.is_none()) {
        *base = Some(picked.clone());
    }
}
