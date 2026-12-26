//! A public projection releases the presence and value along this link to
//! every audience, independent of grants on individual rows. The schema
//! admitted the path (`schema::linked`), so an undeclared one is refused
//! before probing even the empty range. Refusal survives a caught callback
//! error.
use std::ops::RangeInclusive;

use super::{DerivedReads, Unproduced};
use crate::rows::{aspect_key, in_range, out_range, RowKey};
use crate::schema::LinkedInput;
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
    pub fn linked_field(&mut self, input: LinkedInput) -> Result<Option<Value>, Unproduced> {
        if !self.schema.declares_input(self.output, input) {
            return Err(self.undisclosed_link());
        }
        let Some(target) = self.sole(&out_range(self.subject, input.relation))? else {
            return Ok(None);
        };
        let end = match input.back {
            Some(kind) => self.sole(&in_range(target, kind))?,
            None => Some(target),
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
