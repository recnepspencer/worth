//! Path traversal records the global membership region and follows single
//! inward edges. Only witnessed producers may traverse across classes.
use crate::derived::ProducerDefect;
use super::{DerivedReads, ProbeRows, ProducerStop};
use crate::rows::{aspect_key, out_range};
use crate::schema::IndexQuery;
use std::sync::Arc;
use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

impl DerivedReads<'_, '_> {
    pub(super) fn witnessed_access(&mut self) -> Result<(), ProducerStop> {
        if !self
            .schema
            .producer(self.output)
            .is_some_and(|(_, d)| d.witnessed)
        {
            return Err(self.undisclosed_link());
        }
        Ok(())
    }

    pub fn path_field(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<Arc<[Value]>>, ProducerStop> {
        self.witnessed_access()?;
        let allowed = self
            .schema
            .producer(self.output)
            .and_then(|(_, decl)| decl.path_inputs())
            .is_some_and(|path| {
                path.fields.contains(&aspect) || (entity == self.subject && aspect == path.start)
            });
        if !allowed && entity != self.subject {
            return Err(self.undisclosed_link());
        }
        self.witnessed_value(entity, aspect)
    }

    pub(super) fn witnessed_value(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<Arc<[Value]>>, ProducerStop> {
        if self.field_admitted(aspect).is_err()
            || !self
                .schema
                .aspect(aspect)
                .is_ok_and(|a| a.table() == entity.table())
        {
            return Err(self.undisclosed_link());
        }
        self.stored_field(entity, aspect)
    }

    /// Reads a field its caller admitted.
    pub(super) fn stored_field(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<Arc<[Value]>>, ProducerStop> {
        let Some(place) = self.placement(entity)? else {
            return Ok(None);
        };
        let Some(cell) = self.tracked(&aspect_key(place, entity, aspect))? else {
            return Ok(None);
        };
        self.values(&cell).map(Some)
    }

    pub fn path_linked(
        &mut self,
        from: EntityId,
        input: crate::schema::LinkedInput,
    ) -> Result<Option<Value>, ProducerStop> {
        self.witnessed_access()?;
        if !self.schema.declares_input(self.output, input)
            || input.target != crate::schema::LinkedTarget::Direct
            || !self
                .schema
                .relation(input.relation)
                .is_ok_and(|r| r.from() == from.table())
        {
            return Err(self.undisclosed_link());
        }
        let Some(target) = self.sole(&out_range(from, input.relation))? else {
            return Ok(None);
        };
        Ok(self
            .witnessed_value(target, input.field)?
            .and_then(|cell| cell.first().cloned()))
    }
    pub fn path_inner(
        &mut self,
        from: EntityId,
        kind: u32,
    ) -> Result<Option<EntityId>, ProducerStop> {
        if !self
            .schema
            .producer(self.output)
            .and_then(|(_, d)| d.path_inputs())
            .is_some_and(|p| p.inward == kind)
        {
            return Err(self.undisclosed_link());
        }
        self.sole(&out_range(from, kind))
    }

    /// A substitution can be a weak reference, unlike an inward edge.
    pub fn path_target_exists(&mut self, target: EntityId) -> Result<bool, ProducerStop> {
        let allowed = self
            .schema
            .producer(self.output)
            .and_then(|(_, decl)| decl.path_inputs())
            .is_some_and(|path| {
                path.terminal.is_some()
                    && self
                        .schema
                        .relation(path.inward)
                        .is_ok_and(|r| r.to() == target.table())
            });
        if !allowed {
            return Err(self.undisclosed_link());
        }
        Ok(self.placement(target)?.is_some())
    }

    pub fn path_members(
        &mut self,
        witness: Option<EntityId>,
        aspect: SchemaAspectId,
        query: IndexQuery,
    ) -> Result<Vec<EntityId>, ProducerStop> {
        let Some(path) = self
            .schema
            .producer(self.output)
            .and_then(|(_, d)| d.path_inputs())
        else {
            return Err(self.undisclosed_link());
        };
        if (witness.is_none() && path.members != aspect) || self.field_admitted(aspect).is_err() {
            return Err(self.undisclosed_link());
        }
        let owner = if let Some(witness) = witness {
            let classes = self.schema.classes();
            let owner = if let Some(child) = classes.child(witness.table()) {
                self.sole(&out_range(witness, child.via))?
            } else {
                Some(witness)
            };
            let table = self
                .schema
                .aspect(aspect)
                .map_err(|_| self.undisclosed_link())?
                .table();
            if owner.is_none()
                || self.schema.classes().child(table).map(|c| c.owner) != owner.map(|id| id.table())
            {
                return Err(self.undisclosed_link());
            }
            owner
        } else {
            None
        };
        self.region(owner, aspect, query)
    }

    /// The rows of one region, from `owner`'s lane or the whole index.
    pub(super) fn region(
        &mut self,
        owner: Option<EntityId>,
        aspect: SchemaAspectId,
        query: IndexQuery,
    ) -> Result<Vec<EntityId>, ProducerStop> {
        let mut ids = Vec::new();
        let Some(probe) = self.probe.as_mut() else {
            return Err(self.undisclosed_link());
        };
        let region = probe(
            owner,
            aspect,
            query,
            u64::MAX,
            ProbeRows::All(&mut ids, None),
        )
        .map_err(|e| self.fault(e, ProducerDefect::Undeclared))?;
        let read = self.reads.region(self.source, region);
        self.record(read)?;
        Ok(ids)
    }
}

use worth_value::InlineBytes;
impl DerivedReads<'_, '_> {
    /// Publishes a dynamic keyed child node owned by this node.
    pub fn spawn_child(
        &mut self,
        key: InlineBytes,
        payload: InlineBytes,
    ) -> Result<(), ProducerStop> {
        self.witnessed_access()?;
        if !self
            .schema
            .producer(self.output)
            .is_some_and(|(_, decl)| decl.has_children())
        {
            return Err(self.defect(ProducerDefect::Undeclared));
        }
        if self.emitted.children.insert(key, payload).is_some() {
            return Err(self.defect(ProducerDefect::InvalidEmission));
        }
        Ok(())
    }
}
