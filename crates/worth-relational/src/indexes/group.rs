//! Fixed-width signed measures over a typed prefix of an ordered tree.
use super::{ordered::entity_bounds, IndexProbe, IndexSet, IndexSlot, IndexedChange};
use crate::pages::{Incoming, Outgoing, PageCodec, PagedTreeStore, Pages};
use crate::schema::Schema;
use crate::Error;
use std::collections::BTreeMap;
use worth_id::{usize_to_u64, Derivation, Domain, EntityId, SchemaAspectId};
use worth_ptree::{Edit, PTree, Summary};
use worth_value::Value;

type Group = (EntityId, i64);
type Member = (EntityId, i64, EntityId);
type MeasuredTree = PTree<Member, i64, Measure, PagedTreeStore<Member, i64, Measure>>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Measure {
    Exact { count: u64, sum: i128 },
    Overflow,
}

impl Measure {
    fn pair(self) -> Result<(u64, i128), Error> {
        match self {
            Self::Exact { count, sum } => Ok((count, sum)),
            Self::Overflow => Err(Error::AggregateOverflow),
        }
    }
}

impl Summary<Member, i64> for Measure {
    fn empty() -> Self {
        Self::Exact { count: 0, sum: 0 }
    }
    fn entry(_: &Member, value: &i64) -> Self {
        Self::Exact {
            count: 1,
            sum: i128::from(*value),
        }
    }
    fn combine(&self, right: &Self) -> Self {
        // Even u64::MAX copies of either signed endpoint fit i128.
        // Excess count is absorbing, independently of tree shape.
        match (self, right) {
            (Self::Exact { count: a, sum: x }, Self::Exact { count: b, sum: y }) => {
                match (a.checked_add(*b), x.checked_add(*y)) {
                    (Some(count), Some(sum)) => Self::Exact { count, sum },
                    _ => Self::Overflow,
                }
            }
            _ => Self::Overflow,
        }
    }
}

impl PageCodec for Measure {
    type Wire = (u64, i128);
    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        self.pair()
    }
    fn unwire((count, sum): Self::Wire, _: &mut Incoming<'_>) -> Result<Self, Error> {
        let n = i128::from(count);
        if count == 0 || sum < n * i128::from(i64::MIN) || sum > n * i128::from(i64::MAX) {
            return Err(Error::Corrupt("group summary outside signed amount bounds"));
        }
        Ok(Self::Exact { count, sum })
    }
    fn validate_length(&self, len: usize) -> Result<(), Error> {
        if self.pair()?.0 != usize_to_u64(len) {
            return Err(Error::Corrupt("group summary length"));
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct GroupSlot {
    pub(super) binding: [u8; 32],
    pub(super) tree: MeasuredTree,
}

pub(crate) type Contribution = (Member, i64);
pub(crate) type GroupEdit = (Option<Contribution>, Option<Contribution>);

fn collect_side(
    side: &mut Option<Contribution>,
    entity: EntityId,
    fields: Option<&[Value]>,
) -> Result<(), Error> {
    let Some(values) = fields else { return Ok(()) };
    let [Value::Entity(owner), Value::Int(bucket), Value::Int(amount)] = values else {
        return Err(Error::Corrupt("invalid group projection"));
    };
    if side.replace(((*owner, *bucket, entity), *amount)).is_some() {
        return Err(Error::Corrupt("duplicate group member"));
    }
    Ok(())
}

impl GroupSlot {
    pub(super) fn binding(
        schema: &Schema,
        position: usize,
        aspect: SchemaAspectId,
        unit: &str,
    ) -> Result<[u8; 32], Error> {
        let hash = schema.index_binding(Derivation::new(Domain::Declarations), aspect)?;
        Ok(schema.group_binding(hash, position, aspect, unit)?.finish())
    }
    pub(super) fn new(binding: [u8; 32], pages: &Pages) -> Self {
        Self {
            binding,
            tree: PTree::new(PagedTreeStore::over(pages)),
        }
    }

    /// Collapse placement rekeys and restamps before touching any tree page.
    pub(super) fn update<'a, 'b>(
        &mut self,
        changes: impl Iterator<Item = &'a IndexedChange<'b>>,
    ) -> Result<(), Error>
    where
        'b: 'a,
    {
        let mut members = BTreeMap::new();
        for change in changes {
            let entity = change.key.entity();
            let (old, new) = members.entry(entity).or_default();
            collect_side(old, entity, change.before)?;
            collect_side(new, entity, change.after)?;
        }
        let edits = members
            .into_values()
            .filter_map(|pair| IndexSet::project_group(pair, None));
        self.apply_members(edits)
    }

    /// Both settlement and the draft supply one normalized pair per subject.
    fn apply_members(&mut self, members: impl Iterator<Item = GroupEdit>) -> Result<(), Error> {
        let (mut edits, mut puts) = (Vec::new(), Vec::new());
        for (before, after) in members {
            if let Some((key, _)) = before
                && !after.is_some_and(|(next, _)| next == key)
            {
                edits.push(Edit::Remove(key));
            }
            if let Some((key, value)) = after {
                puts.push(Edit::Put(key, value))
            }
        }
        edits.extend(puts);
        if !edits.is_empty() {
            let tree = self.tree.edit_batch(edits)?;
            tree.summary().validate_length(tree.len())?;
            self.tree = tree;
        }
        Ok(())
    }

    fn total(&self, (owner, bucket): Group) -> Result<(u64, i128), Error> {
        let (first, last) = entity_bounds();
        self.tree
            .range_summary((owner, bucket, first)..=(owner, bucket, last))?
            .pair()
    }
}

impl IndexSet {
    /// A single-bucket read sees only its side of a move. Floors and
    /// settlement retain both sides. Restamps never change a measure.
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

    pub(crate) fn group_total(
        &self,
        schema: &Schema,
        position: usize,
        group: Group,
    ) -> Result<(u64, i128), Error> {
        self.measured_slot(schema, position)?.total(group)
    }

    /// One persistent scratch root per measured slot, regardless of group count.
    pub(crate) fn group_prefix(
        &self,
        schema: &Schema,
        position: usize,
        changes: Vec<GroupEdit>,
    ) -> Result<impl Fn(Group) -> Result<(u64, i128), Error> + use<>, Error> {
        let mut scratch = self.measured_slot(schema, position)?.clone();
        scratch.apply_members(changes.into_iter())?;
        Ok(move |group| scratch.total(group))
    }

    fn measured_slot(&self, schema: &Schema, position: usize) -> Result<&GroupSlot, Error> {
        self.check_slots(schema)?;
        let Some(IndexSlot::GroupSum(index)) = self.slots.get(position) else {
            return Err(Error::Schema("expected measured index"));
        };
        Ok(index)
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
