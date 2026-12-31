//! Read-only views of the admitted program. No caller owns a layout registry.
use super::entity::Owner;
use super::{ClassSide, EntityLayout, FieldSlot, Lowered, SettledWork};
use crate::Error;
use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::{FieldDecl, Formula};
use worth_relational::Schema;

impl Lowered {
    pub(crate) fn schema(&self) -> &Schema {
        &self.schema
    }
    pub(crate) fn group_table(&self, subject: &std::any::TypeId) -> Option<&TableId> {
        self.groups.get(subject)
    }
    pub(crate) fn settled_work(&self, producer: &str) -> SettledWork {
        self.meters
            .get(producer)
            .map(|meter| meter.read())
            .unwrap_or_default()
    }
    pub(crate) fn check_read(&self) -> Result<(), Error> {
        self.settlement.check()
    }
    pub(crate) fn confine<R, E>(
        &self,
        refused: impl FnOnce(Error) -> E,
        callback: impl FnOnce() -> Result<R, E>,
    ) -> Result<R, E> {
        self.settlement.confine(refused, callback)
    }
    pub(crate) fn track_work(&self, work: worth_exec::Work) -> worth_exec::Work {
        self.settlement.track_work(work)
    }
}

impl FieldSlot {
    pub(crate) fn aspect(self) -> SchemaAspectId {
        self.aspect
    }
}

impl Owner {
    pub(crate) fn relation(self) -> u32 {
        self.relation
    }
    pub(crate) fn aspect(self) -> SchemaAspectId {
        self.aspect
    }
}

impl EntityLayout {
    pub(crate) fn name(&self) -> &'static str {
        self.name
    }
    pub(crate) fn table(&self) -> TableId {
        self.table
    }
    pub(crate) fn fields(&self) -> &'static [FieldDecl] {
        self.fields
    }
    pub(crate) fn field_slots(&self) -> impl ExactSizeIterator<Item = FieldSlot> + '_ {
        self.slots.iter().copied()
    }
    pub(crate) fn owner(&self) -> Option<Owner> {
        self.owner
    }
    pub(crate) fn endpoints(&self) -> Option<SchemaAspectId> {
        self.endpoints
    }
    pub(crate) fn class_parent(&self) -> Option<(usize, TableId)> {
        match self.class {
            Some(ClassSide::Child { via, owner }) => Some((via, owner)),
            Some(ClassSide::Owner) | None => None,
        }
    }
    pub(crate) fn owns_class(&self) -> bool {
        matches!(self.class, Some(ClassSide::Owner))
    }
    pub(crate) fn derivation(&self, field: &usize) -> Option<&Formula> {
        self.derivations.get(field)
    }
    pub(crate) fn evaluated_formula_slot(&self, field: usize) -> Result<FieldSlot, Error> {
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
    pub(crate) fn value_aspect(&self, index: usize) -> Result<SchemaAspectId, Error> {
        self.evaluated
            .get(&index)
            .copied()
            .map_or_else(|| self.aspect_of(index), Ok)
    }
    pub(crate) fn value_field(&self, aspect: SchemaAspectId) -> Option<usize> {
        self.field_of(aspect).or_else(|| {
            self.evaluated
                .iter()
                .find_map(|(i, output)| (*output == aspect).then_some(*i))
        })
    }
}
