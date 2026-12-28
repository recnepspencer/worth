//! A public projection releases the presence and value along this link to
//! every audience, independent of grants on individual rows. The schema
//! admitted the path (`schema::linked`), so an undeclared one is refused
//! before probing even the empty range. Refusal survives a caught callback
//! error.
use std::ops::RangeInclusive;

use super::{DerivedReads, Unproduced};
use crate::rows::{aspect_key, class_child_id, in_range, out_range, RowKey};
use crate::schema::{LinkedInput, LinkedTarget};
use worth_id::EntityId;
use worth_value::Value;

impl DerivedReads<'_, '_> {
    pub fn undisclosed_link(&mut self) -> Unproduced {
        self.undisclosed = true;
        Unproduced::refused("release unavailable")
    }

    /// The projected value at the end of a declared `input`, or `None`
    /// where an edge, the row or its field is absent. Each edge range, the
    /// row's placement and that one field are the whole dependency.
    pub fn linked_field(
        &mut self,
        input: LinkedInput,
        key: Option<&[u8]>,
    ) -> Result<Option<Value>, Unproduced> {
        if !self.schema.declares_input(self.output, input)
            || key.is_some() != (input.target == LinkedTarget::KeyedChild)
        {
            return Err(self.undisclosed_link());
        }
        let Some(target) = self.sole(&out_range(self.subject, input.relation))? else {
            return Ok(None);
        };
        let end = match input.target {
            LinkedTarget::Direct => Some(target),
            LinkedTarget::Back(kind) => self.sole(&in_range(target, kind))?,
            LinkedTarget::KeyedChild => {
                let table = self
                    .schema
                    .aspect(input.field)
                    .map_err(|_| self.undisclosed_link())?
                    .table();
                let Some(class) = self.schema.classes().child(table) else {
                    return Err(self.undisclosed_link());
                };
                // Even a cross-context link releases no child outside the subject's scope.
                let scope = self.placement(self.subject)?.map(|place| place.scope);
                if scope.is_none() || self.placement(target)?.map(|place| place.scope) != scope {
                    return Ok(None);
                }
                // The address alone is not authority. Check only this owner's edge,
                // including its absence, before touching placement or payload.
                let child =
                    class_child_id(table, target, key.ok_or_else(|| self.undisclosed_link())?);
                self.has_edge(child, class.via, target)?.then_some(child)
            }
        };
        let Some(end) = end else { return Ok(None) };
        let Some(place) = self.placement(end)? else {
            return Ok(None);
        };
        let Some(cell) = self.tracked(&aspect_key(place, end, input.field))? else {
            return Ok(None);
        };
        Ok(self.values(&cell)?.first().cloned())
    }

    /// The one standing row an adjacency names. An emitted row that has
    /// left keeps its authored edges until its names settle.
    pub(super) fn sole(
        &mut self,
        range: &RangeInclusive<RowKey>,
    ) -> Result<Option<EntityId>, Unproduced> {
        let mut named = Vec::new();
        self.scan_keys(range, |key, _| named.push(key.item()))?;
        let mut standing = None;
        for id in named {
            if self.placement(id)?.is_some() && standing.replace(id).is_some() {
                return Err(self.undisclosed_link());
            }
        }
        Ok(standing)
    }
}
