//! Outputs can reveal only what every audience of the subject sees.
//! Ordinary reads require a positive class proof for every live target.
//! Projection and witness reads have separate, explicit release contracts.

use crate::schema::ProducerDefect;
use worth_authz::FieldPolicy;
use worth_id::{EntityId, SchemaAspectId};

use super::{DerivedReads, ProducerStop};
use crate::rows::{out_key, out_range, NO_ITEM};

impl DerivedReads<'_, '_> {
    /// A tracked edge, including the negative lookup.
    pub(super) fn has_edge(
        &mut self,
        from: EntityId,
        kind: u32,
        to: EntityId,
    ) -> Result<bool, ProducerStop> {
        Ok(self.tracked(&out_key(from, kind, to))?.is_some())
    }

    pub(crate) fn disclosed_with_subject(
        &mut self,
        entity: EntityId,
    ) -> Result<bool, ProducerStop> {
        if entity == self.subject {
            return Ok(true);
        }
        let Some(owner) = self.subject_discloser()? else {
            return Ok(false);
        };
        // The immediate owner may itself be disclosed with a parent.
        if entity == owner {
            return Ok(true);
        }
        let Some(child) = self.schema.classes().child(entity.table()) else {
            return Ok(false);
        };
        Ok(child.owner == owner.table() && self.has_edge(entity, child.via, owner)?)
    }

    pub(super) fn class_placement(
        &mut self,
        entity: EntityId,
    ) -> Result<Option<crate::rows::DirectoryRow>, ProducerStop> {
        let disclosed = self.disclosed_with_subject(entity)?;
        let place = self.placement(entity)?;
        if crate::kernel::outside_class(place.is_some(), disclosed) {
            return Err(self.defect(ProducerDefect::OutsideClass));
        }
        Ok(place)
    }

    /// Only a classed subject may scan its own cluster.
    pub(super) fn admit_cluster(&mut self, cluster: u64) -> Result<(), ProducerStop> {
        if self.subject_discloser()?.is_none()
            || self.placement(self.subject)?.map(|place| place.cluster) != Some(cluster)
        {
            return Err(self.defect(ProducerDefect::OutsideClass));
        }
        Ok(())
    }

    /// Every output policy must dominate each input policy. Even a
    /// zero-field output discloses existence.
    pub(super) fn admit_fields(&mut self, aspect: SchemaAspectId) -> Result<(), ProducerStop> {
        self.field_admitted(aspect).map_err(|d| self.defect(d))
    }

    pub(super) fn field_admitted(&self, aspect: SchemaAspectId) -> Result<(), ProducerDefect> {
        if !self.schema.pick_links(aspect).is_empty() {
            return Err(ProducerDefect::OutsideClass);
        }
        self.check_policies(aspect)
    }

    /// A different row in this class can point at a different supplier.
    /// Only a point read on the subject can use its linked-owner fences.
    pub(super) fn admit_point(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<(), ProducerStop> {
        for link in self.schema.pick_links(aspect) {
            if entity != self.subject || !self.schema.pick_links(self.output).contains(link) {
                return Err(self.defect(ProducerDefect::OutsideClass));
            }
        }
        self.check_policies(aspect).map_err(|d| self.defect(d))
    }

    fn check_policies(&self, aspect: SchemaAspectId) -> Result<(), ProducerDefect> {
        // A measured output may read its source fields, but no producer
        // can address the internal projection as an input.
        let input = self
            .schema
            .aspect(aspect)
            .ok()
            .filter(|a| a.group_slot().is_none());
        let (Some(read), Ok(output)) = (input, self.schema.aspect(self.output)) else {
            return Err(ProducerDefect::Undeclared);
        };
        let output = match output.policies() {
            [] => &[FieldPolicy::Open][..],
            fields => fields,
        };
        let dominated = read.policies().iter().all(|&p_in| {
            (output.iter()).all(|&p_out| FieldPolicy::fed([p_out, p_in]) == Some(p_out))
        });
        match dominated {
            true => Ok(()),
            // The output's own policies would disclose the field more widely.
            false => Err(ProducerDefect::OutsideClass),
        }
    }

    /// A stored standing can follow just the bound owner link of this
    /// subject. The target must release its presence for linked reads.
    pub(crate) fn name_scope(
        &mut self,
        link: Option<(EntityId, SchemaAspectId)>,
        scheme: u32,
    ) -> Result<Option<EntityId>, ProducerStop> {
        let Some((row, aspect)) = link else {
            return self.subject_scope().map(Some);
        };
        let schema = self.schema;
        let Some(table) = schema.scheme(scheme).ok().and_then(|s| s.entity_table()) else {
            return Err(self.undisclosed_link());
        };
        let Some(class) = schema.classes().child(table) else {
            return Err(self.undisclosed_link());
        };
        let relation = schema.relations().find(|r| {
            r.from() == row.table()
                && r.to() == class.owner
                && r.linked_field() == Some((aspect, false))
        });
        let Some(relation) = relation else {
            return Err(self.undisclosed_link());
        };
        let cell = self.get(row, aspect)?;
        let Some([worth_value::Value::Entity(owner)]) = cell.as_deref() else {
            return Ok(None);
        };
        let owner = *owner;
        if !self.has_edge(row, relation.kind(), owner)? || self.placement(owner)?.is_none() {
            return Ok(None);
        }
        Ok(Some(owner))
    }

    /// Check the native owner edge before reading a foreign projection.
    pub(crate) fn projected_holder(
        &mut self,
        id: EntityId,
        owner: EntityId,
        field: SchemaAspectId,
    ) -> Result<bool, ProducerStop> {
        self.admit_table_order(id.table())?;
        let Some(class) = self.schema.classes().child(id.table()) else {
            return Ok(false);
        };
        if !self.has_edge(id, class.via, owner)? {
            return Ok(false);
        }
        let Some(at) = self.placement(id)? else {
            return Ok(false);
        };
        Ok(self
            .tracked(&crate::rows::aspect_key(at, id, field))?
            .is_some())
    }

    /// The name gate and index scope, falling back to self outside a class.
    pub(crate) fn subject_scope(&mut self) -> Result<EntityId, ProducerStop> {
        Ok(self.subject_discloser()?.unwrap_or(self.subject))
    }

    pub(super) fn subject_discloser(&mut self) -> Result<Option<EntityId>, ProducerStop> {
        if let Some(known) = self.discloser_of_subject {
            return Ok(known);
        }
        let entity = self.subject;
        let classes = self.schema.classes();
        let owner = if let Some(child) = classes.child(entity.table()) {
            let mut owner = None;
            self.scan_keys(&out_range(entity, child.via), |key, _| {
                if key.item() != NO_ITEM {
                    owner.get_or_insert(key.item());
                }
            })?;
            owner
        } else {
            classes.class_of(entity.table()).map(|_| entity)
        };
        self.discloser_of_subject = Some(owner);
        Ok(owner)
    }
}

impl DerivedReads<'_, '_> {
    /// Stable key origins are fresh authored births in this exact class.
    pub fn admit_origin(&mut self, id: EntityId) -> Result<(), ProducerStop> {
        if id.generation() != 0
            && self.schema.key_origin_table(id.table())
            && self.disclosed_with_subject(id)?
            && let Some(origin) = self.placement(id)?
            && self
                .placement(self.subject)?
                .is_some_and(|p| p.scope == origin.scope)
        {
            return Ok(());
        }
        Err(self.defect(ProducerDefect::OutsideClass))
    }
}
