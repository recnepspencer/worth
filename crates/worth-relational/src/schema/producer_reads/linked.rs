//! A public projection releases the presence and value along this link to
//! every audience, independent of grants on individual rows. Check before
//! probing even the empty range. Refusal survives a caught callback error.
use super::{DerivedReads, Unproduced};
use crate::rows::{aspect_key, out_range};
use worth_id::SchemaAspectId;
use worth_value::Value;

impl DerivedReads<'_, '_> {
    pub fn undisclosed_link(&mut self) -> Unproduced {
        self.undisclosed = true;
        Unproduced::refused("release unavailable")
    }

    pub fn linked_field(
        &mut self,
        kind: u32,
        field: SchemaAspectId,
    ) -> Result<Option<Value>, Unproduced> {
        let declared = self
            .schema
            .producer(self.output)
            .is_some_and(|(_, d)| d.linked_inputs().contains(&(kind, field)));
        let (Ok(relation), Ok(input)) = (self.schema.relation(kind), self.schema.aspect(field))
        else {
            return Err(self.undisclosed_link());
        };
        if !declared
            || relation.from() != self.subject.table()
            || relation.to() != input.table()
            || relation.max_out() != Some(1)
            || relation.identified().is_some()
            || relation.symmetric()
            || self.schema.produces(field)
            || self.schema.emitted(input.table())
            || self.schema.emitted_link(kind)
            || relation.linked_field().is_some_and(|(id, _)| {
                !self
                    .schema
                    .aspect(id)
                    .is_ok_and(|a| a.policies() == [worth_authz::FieldPolicy::Open])
            })
            || input.projection_identity().is_none()
        {
            return Err(self.undisclosed_link());
        }
        let mut target = None;
        let count = self.scan_keys(&out_range(self.subject, kind), |key, _| {
            target = Some(key.item())
        })?;
        let Some(id) = target else { return Ok(None) };
        if count != 1 || id.table() != relation.to() {
            return Err(self.undisclosed_link());
        }
        let Some(place) = self.placement(id)? else {
            return Err(self.undisclosed_link());
        };
        let Some(cell) = self.tracked(&aspect_key(place, id, field))? else {
            return Ok(None);
        };
        Ok(self.values(&cell)?.first().cloned())
    }
}
