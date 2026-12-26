//! Typed causal inspection on one freshly fenced view of the pin.

use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::{Declares, Entity, EntityRef, FieldId, FieldRef, FieldType, WorthEntity};
use worth_relational::{CausalBudget, CausalField, DerivedCauseTree, EntityLineage, ImpactReport};

use super::PinnedSnapshot;
use crate::home::Core;
use crate::Error;

pub(super) fn value_aspect(
    core: &Core,
    table: TableId,
    index: usize,
) -> Result<SchemaAspectId, Error> {
    let layout = core.lowered.layout(table)?;
    layout
        .evaluated
        .get(&index)
        .copied()
        .map_or_else(|| layout.aspect_of(index), Ok)
}

fn field_of(core: &Core, table: TableId, aspect: SchemaAspectId) -> Option<FieldId> {
    let layout = core.lowered.layout(table).ok()?;
    let index = layout.field_of(aspect).or_else(|| {
        layout
            .evaluated
            .iter()
            .find_map(|(i, output)| (*output == aspect).then_some(*i))
    })?;
    core.program.entity(layout.name)?.field_id(index)
}

impl<P> PinnedSnapshot<P> {
    /// The live name and visible links of a named, disclosed entity.
    pub fn lineage_of<E: WorthEntity>(
        &self,
        entity: EntityRef<E>,
    ) -> Result<Option<EntityLineage<EntityRef<E>>>, Error>
    where
        P: Declares<Entity, E>,
    {
        let lineage = self
            .pinned()?
            .read(|view| Ok(view.lineage_of(entity.id())?))?;
        Ok(lineage.map(|lineage| EntityLineage {
            entity,
            name: lineage.name,
            parents: lineage.parents,
            successors: lineage.successors,
        }))
    }

    /// The declared fields a derived or evaluated value depends on.
    pub fn why_derived<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<Option<DerivedCauseTree<FieldId>>, Error>
    where
        P: Declares<Entity, E>,
    {
        let core = &self.pinned()?.core;
        let aspect = value_aspect(core, E::ENTITY.table(), field.index())?;
        // Admission follows stored formula text to rule out cycles.
        // Only reads of evaluated values are edges of the value chain.
        let project = |table, aspect| {
            let field = field_of(core, table, aspect)?;
            (value_aspect(core, table, field.index()).ok()? == aspect).then_some(field)
        };
        self.pinned()?.read(|view| {
            Ok(view.why_derived(
                entity.id(),
                CausalField::new(aspect, &project)
                    .with_memos(super::memo::trace::read(self.pinned()?, view)?),
                budget,
            )?)
        })
    }

    /// Disclosed downstream fields and the static rules reading them or
    /// the requested field.
    pub fn impact<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<ImpactReport<FieldId>, Error>
    where
        P: Declares<Entity, E>,
    {
        let core = &self.pinned()?.core;
        let aspect = value_aspect(core, E::ENTITY.table(), field.index())?;
        let project = |table, aspect| field_of(core, table, aspect);
        self.pinned()?.read(|view| {
            Ok(view.impact(
                entity.id(),
                CausalField::new(aspect, &project)
                    .with_memos(super::memo::trace::read(self.pinned()?, view)?),
                budget,
            )?)
        })
    }
}
