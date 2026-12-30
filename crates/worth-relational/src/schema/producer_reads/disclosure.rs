//! Outputs can reveal only what every audience of the subject sees.
//! Test just the edge to this owner. Foreign and absent children then
//! give identical answers and neither subscribes to foreign changes.

use worth_authz::FieldPolicy;
use worth_id::{EntityId, SchemaAspectId};

use super::{DerivedReads, Unproduced};
use crate::rows::{out_key, out_range, NO_ITEM};

impl DerivedReads<'_, '_> {
    /// A tracked edge, including the negative lookup.
    pub(super) fn has_edge(
        &mut self,
        from: EntityId,
        kind: u32,
        to: EntityId,
    ) -> Result<bool, Unproduced> {
        Ok(self.tracked(&out_key(from, kind, to))?.is_some())
    }

    pub(crate) fn disclosed_with_subject(&mut self, entity: EntityId) -> Result<bool, Unproduced> {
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

    /// Only a classed subject may scan its own cluster.
    pub(super) fn admit_cluster(&mut self, cluster: u64) -> Result<bool, Unproduced> {
        if self.subject_discloser()?.is_none() {
            return Err(Unproduced::refused(
                "a derived output scans its cluster only when its table is disclosed with an owner",
            ));
        }
        let subject = self.subject;
        Ok(self.placement(subject)?.map(|placement| placement.cluster) == Some(cluster))
    }

    /// Every output policy must dominate each input policy. Even a
    /// zero-field output discloses existence.
    pub(super) fn admit_fields(&self, aspect: SchemaAspectId) -> Result<(), Unproduced> {
        // A measured output may read its source fields, but no producer
        // can address the internal projection as an input.
        let input = self
            .schema
            .aspect(aspect)
            .ok()
            .filter(|a| a.group_slot().is_none());
        let (Some(read), Ok(output)) = (input, self.schema.aspect(self.output)) else {
            return Err(Unproduced::refused(
                "a derived output read an undeclared aspect",
            ));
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
            false => Err(Unproduced::refused(
                "a derived output read a field its own field policies would disclose more widely",
            )),
        }
    }

    /// The name gate and index scope, falling back to self outside a class.
    pub(crate) fn subject_scope(&mut self) -> Result<EntityId, Unproduced> {
        Ok(self.subject_discloser()?.unwrap_or(self.subject))
    }

    pub(super) fn subject_discloser(&mut self) -> Result<Option<EntityId>, Unproduced> {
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
    pub fn admit_origin(&mut self, id: EntityId) -> Result<(), Unproduced> {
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
        Err(Unproduced::refused("unavailable authored key origin"))
    }
}
