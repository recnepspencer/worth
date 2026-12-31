//! Read-only views of the admitted program. No caller owns a layout registry.
use super::entity::Owner;
use super::{ClassSide, EntityLayout, FieldSlot, Lowered, SettledWork};
use crate::Error;
use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::{lowering::FieldDecl, lowering::Formula};
use worth_relational::Schema;

impl Lowered {
    pub fn schema(&self) -> &Schema {
        &self.schema
    }
    pub fn group_table(&self, subject: &std::any::TypeId) -> Option<&TableId> {
        self.groups.get(subject)
    }
    pub fn settled_work(&self, producer: &str) -> SettledWork {
        self.meters
            .get(producer)
            .map(|meter| meter.read())
            .unwrap_or_default()
    }
    pub fn confinement(&self) -> &super::SettlementConfinement {
        &self.settlement
    }
}

impl FieldSlot {
    pub fn aspect(self) -> SchemaAspectId {
        self.aspect
    }
}

impl Owner {
    pub fn relation(self) -> u32 {
        self.relation
    }
    pub fn aspect(self) -> SchemaAspectId {
        self.aspect
    }
}

impl EntityLayout {
    pub fn name(&self) -> &'static str {
        self.name
    }
    pub fn table(&self) -> TableId {
        self.table
    }
    pub fn fields(&self) -> &'static [FieldDecl] {
        self.fields
    }
    pub fn field_slots(&self) -> impl ExactSizeIterator<Item = FieldSlot> + '_ {
        self.slots.iter().copied()
    }
    pub fn owner(&self) -> Option<Owner> {
        self.owner
    }
    pub fn endpoints(&self) -> Option<SchemaAspectId> {
        self.endpoints
    }
    pub fn class_parent(&self) -> Option<(usize, TableId)> {
        match self.class {
            Some(ClassSide::Child { via, owner }) => Some((via, owner)),
            Some(ClassSide::Owner) | None => None,
        }
    }
    pub fn owns_class(&self) -> bool {
        matches!(self.class, Some(ClassSide::Owner))
    }
    pub fn derivation(&self, field: &usize) -> Option<&Formula> {
        self.derivations.get(field)
    }
    pub fn evaluated_formula_slot(&self, field: usize) -> Result<FieldSlot, Error> {
        let aspect = self
            .evaluated
            .get(&field)
            .copied()
            .ok_or(Error::unsupported(self.name, "a formula field"))?;
        Ok(FieldSlot {
            aspect,
            members: None,
        })
    }
    pub fn value_aspect(&self, index: usize) -> Result<SchemaAspectId, Error> {
        self.evaluated
            .get(&index)
            .copied()
            .map_or_else(|| self.aspect_of(index), Ok)
    }
    pub fn value_field(&self, aspect: SchemaAspectId) -> Option<usize> {
        self.field_of(aspect).or_else(|| {
            self.evaluated
                .iter()
                .find_map(|(i, output)| (*output == aspect).then_some(*i))
        })
    }
}
