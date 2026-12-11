//! How a typed row's slots are laid into its field aspects and read back.
//! A write touches only the aspects whose value changed: a set field puts
//! its cell, a cleared field puts the empty clear tombstone (so a merge
//! tells a deliberate clear from a field never written), and an untouched
//! field is not written at all. Unique keys, the owner aspect and derived
//! index aspects are recomputed only when one of their inputs moved.

use worth_authz::{DisclosedField, DisclosedOptional, DisclosedRow};
use worth_id::{Derivation, Domain, EntityId, SchemaAspectId};
use worth_value::{encode_column, InlineBytes, Value};

use super::entity::{Derived, EntityLayout, FieldSlot, UniqueKey};
use crate::Error;

/// One aspect write: `Some` puts the cell (empty: the clear tombstone),
/// `None` removes the aspect.
pub(crate) type AspectWrite = (SchemaAspectId, Option<Vec<Value>>);

/// A row's slots and its owner, before or after a write.
pub(crate) type RowState<'a> = (&'a [Option<Value>], Option<EntityId>);

impl FieldSlot {
    /// The cell holding `value`: its members for an additive set, in the
    /// ascending canonical byte order an additive-set merge keeps (so a
    /// merged set and the same set written again are one cell), else the
    /// one value.
    pub(crate) fn cell(&self, value: &Value) -> Result<Vec<Value>, Error> {
        let Some(members) = self.members else {
            return Ok(vec![value.clone()]);
        };
        let mut keyed = Vec::new();
        for member in members.members(value)? {
            keyed.push((encode_column(&vec![member.clone()])?, member));
        }
        keyed.sort_by(|left, right| left.0.as_bytes().cmp(right.0.as_bytes()));
        Ok(keyed.into_iter().map(|(_, member)| member).collect())
    }

    /// The value a stored cell holds: `None` for the clear tombstone (an
    /// additive set's empty cell is its empty set).
    pub(crate) fn value(&self, cell: &[Value]) -> Result<Option<Value>, Error> {
        match (self.members, cell) {
            (Some(members), cell) => Ok(Some(members.rebuild(cell)?)),
            (None, []) => Ok(None),
            (None, [value, ..]) => Ok(Some(value.clone())),
        }
    }

    /// The field as disclosed, from its aspect's verdict: a present secret
    /// is revealable, an absent additive set is its empty set.
    pub(crate) fn disclosed(
        &self,
        verdict: DisclosedOptional<std::sync::Arc<[Value]>>,
    ) -> Result<Option<DisclosedField>, Error> {
        let present = |value: Option<Value>| match value {
            Some(value) => DisclosedOptional::Present(value),
            None => DisclosedOptional::Absent,
        };
        let verdict = match verdict {
            DisclosedOptional::Withheld => DisclosedOptional::Withheld,
            DisclosedOptional::Present(cell) => present(self.value(&cell)?),
            DisclosedOptional::Absent => present(self.value(&[])?),
        };
        Ok(verdict.into_field())
    }
}

impl FieldSlot {
    /// The field a disclosed row of its aspect holds: an additive set's
    /// members rebuilt (when every member is disclosed), the clear
    /// tombstone as nothing.
    pub(crate) fn landed(&self, row: &DisclosedRow) -> Result<Option<DisclosedField>, Error> {
        let Some(members) = self.members else {
            return Ok(row.field(0).cloned());
        };
        let mut values = Vec::with_capacity(row.fields().len());
        for field in row.fields() {
            match field.value() {
                Some(value) => values.push(value.clone()),
                None => return Ok(Some(field.clone())),
            }
        }
        Ok(DisclosedOptional::Present(members.rebuild(&values)?).into_field())
    }
}

impl EntityLayout {
    /// The aspect writes taking a row from `before` to `after`.
    pub(crate) fn writes(
        &self,
        before: RowState<'_>,
        after: RowState<'_>,
    ) -> Result<Vec<AspectWrite>, Error> {
        let n = self.fields.len();
        if before.0.len() != n || after.0.len() != n {
            return Err(Error::unsupported(
                self.name,
                "a row has one slot per declared field",
            ));
        }
        let moved = |field: &usize| before.0.get(*field) != after.0.get(*field);
        let mut writes = Vec::new();
        let slots = self
            .slots
            .iter()
            .zip(self.fields)
            .zip(before.0)
            .zip(after.0);
        for (((slot, field), old), new) in slots {
            // A derived field is the commit's output: a write never stores it.
            if old != new && field.derivation().is_none() {
                let cell = new.as_ref().map(|value| slot.cell(value)).transpose()?;
                writes.push((slot.aspect, Some(cell.unwrap_or_default())));
            }
        }
        let reparented = before.1 != after.1;
        for key in &self.uniques {
            if key.fields.iter().any(moved) || (key.with_parent && reparented) {
                let old = unique_digest(key, before)?;
                let new = unique_digest(key, after)?;
                if old != new {
                    writes.push((key.aspect, new.map(|digest| vec![digest])));
                }
            }
        }
        if let (Some(owner), Some(parent), true) = (self.owner, after.1, reparented) {
            writes.push((owner.aspect, Some(vec![Value::Entity(parent)])));
        }
        for derived in &self.derived {
            if derived.source.inputs().iter().any(moved) {
                let old = derived_value(&derived.source, before.0);
                let new = derived_value(&derived.source, after.0);
                if old != new {
                    writes.push((derived.aspect, new));
                }
            }
        }
        Ok(writes)
    }

    /// The declared slots of a row, each field read from its stored cell
    /// by `cell` (`None` where the field aspect is absent).
    pub(crate) fn slots(
        &self,
        mut cell: impl FnMut(SchemaAspectId) -> Result<Option<Vec<Value>>, Error>,
    ) -> Result<Vec<Option<Value>>, Error> {
        let mut slots = Vec::with_capacity(self.slots.len());
        for slot in &self.slots {
            slots.push(slot.value(&cell(slot.aspect)?.unwrap_or_default())?);
        }
        Ok(slots)
    }
}

fn unique_digest(key: &UniqueKey, (slots, parent): RowState<'_>) -> Result<Option<Value>, Error> {
    let mut hash = Derivation::new(Domain::Unique);
    if key.with_parent {
        let Some(parent) = parent else {
            return Ok(None);
        };
        hash = hash.framed(encode_column(&Value::Entity(parent))?.as_bytes());
    }
    for field in &key.fields {
        let Some(Some(value)) = slots.get(*field) else {
            return Ok(None);
        };
        hash = hash.framed(encode_column(value)?.as_bytes());
    }
    let digest = InlineBytes::from_array(&hash.finish());
    Ok(Some(Value::Bytes(digest)))
}

fn derived_value(source: &Derived, slots: &[Option<Value>]) -> Option<Vec<Value>> {
    let value = |field: &usize| slots.get(*field).and_then(Option::as_ref);
    match source {
        Derived::Interval { start, end } => Some(vec![value(start)?.clone(), value(end)?.clone()]),
        Derived::Corners { field, axes } => {
            value(field).and_then(|value| super::spatial::corners(value, *axes))
        }
        Derived::Joined(fields) => {
            let texts: Vec<&str> = fields
                .iter()
                .filter_map(|field| match value(field) {
                    Some(Value::Text(text)) => Some(&**text),
                    _ => None,
                })
                .collect();
            (!texts.is_empty()).then(|| vec![Value::text(texts.join("\n"))])
        }
    }
}
