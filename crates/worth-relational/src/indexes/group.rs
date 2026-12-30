use super::{IndexProbe, IndexSet, IndexSlot, IndexedChange};
pub(crate) use crate::schema::{key_bytes, Contribution, GroupEdit};
use crate::schema::{Group, ReductionPlan, ReductionSlot, Schema, Total};
use crate::Error;
use std::sync::Arc;
use worth_id::{EntityId, SchemaAspectId};

impl ReductionSlot {
    pub(super) fn update(
        &self,
        plan: &ReductionPlan,
        pages: &crate::pages::Pages,
        changes: &[IndexedChange<'_>],
    ) -> Result<Self, Error> {
        // Combine removal and reinsertion across placement changes before
        // touching a cold tree. The immutable member id stays the same.
        let mut rows = crate::schema::ReductionRows::new();
        for change in changes {
            let [prior, next] = change.deadlines;
            let (old, new) = rows.entry(change.key.entity()).or_default();
            if let Some(fields) = change.before
                && old.replace((fields, prior)).is_some()
            {
                return Err(Error::Corrupt("duplicate old member"));
            }
            if let Some(fields) = change.after
                && new.replace((fields, next)).is_some()
            {
                return Err(Error::Corrupt("duplicate new member"));
            }
        }
        rows.retain(|_, (old, new)| old != new);
        self.apply(plan, pages, rows)
    }
}
impl IndexSet {
    fn reduction(
        &self,
        schema: &Schema,
        position: usize,
    ) -> Result<&Arc<dyn crate::schema::Index>, Error> {
        self.check_slots(schema)?;
        let Some(IndexSlot::Reduction(slot)) = self.slots.get(position) else {
            return Err(Error::Schema("expected reduction"));
        };
        slot.index()
    }
    pub(crate) fn reduced(
        &self,
        schema: &Schema,
        position: usize,
        owner: EntityId,
        key: &[u8],
    ) -> Result<Vec<u8>, Error> {
        schema.record_reduction_read();
        self.reduction(schema, position)?.read(owner, key)
    }
    pub(crate) fn group_deadline(
        &self,
        schema: &Schema,
        position: usize,
        owner: EntityId,
        key: &[u8],
        sample: Option<i64>,
    ) -> Result<Option<i64>, Error> {
        self.reduction(schema, position)?
            .deadline(owner, key, sample)
    }
    pub(crate) fn group_total(
        &self,
        schema: &Schema,
        position: usize,
        group: Group,
    ) -> Result<Total, Error> {
        self.reduction(schema, position)?.total(group)
    }
    pub(crate) fn group_prefix(
        &self,
        schema: &Schema,
        position: usize,
        changes: Vec<GroupEdit>,
    ) -> Result<impl Fn(Group) -> Result<Total, Error> + use<>, Error> {
        let scratch = self.reduction(schema, position)?.staged(changes)?;
        Ok(move |group| scratch.total(group))
    }
    pub(crate) fn project_group(
        (before, after): GroupEdit,
        group: Option<Group>,
    ) -> Option<GroupEdit> {
        let keep =
            |&((owner, bucket, _), _): &Contribution| group.is_none_or(|g| g == (owner, bucket));
        let before = before.filter(keep);
        let after = after.filter(keep);
        (before != after).then_some((before, after))
    }
}
impl IndexProbe {
    pub(crate) fn group_seen(&self, aspect: SchemaAspectId) -> Option<(Group, (u64, i128))> {
        if let Self::Group {
            aspect: a,
            owner,
            bucket,
            seen,
        } = self
            && *a == aspect
        {
            return Some(((*owner, *bucket), *seen));
        }
        None
    }
}
