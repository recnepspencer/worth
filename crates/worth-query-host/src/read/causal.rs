//! Typed causal inspection on one freshly fenced view of the pin.

use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::{Declares, Entity, EntityRef, FieldId, FieldRef, FieldType, WorthEntity};
use worth_relational::{
    CausalBudget, CausalField, DerivedCauseTree, EntityLineage, ImpactReport, ReadView,
};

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
        Ok(lineage.map(|lineage| lineage.of(entity)))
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
        // Admission follows stored formula text to rule out cycles.
        // Only reads of evaluated values are edges of the value chain.
        let project = |table, aspect| {
            let field = field_of(core, table, aspect)?;
            (value_aspect(core, table, field.index()).ok()? == aspect).then_some(field)
        };
        self.caused::<E, _>(field.index(), &project, |view, field| {
            view.why_derived(entity.id(), field, budget)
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
        let project = |table, aspect| field_of(core, table, aspect);
        self.caused::<E, _>(field.index(), &project, |view, field| {
            view.impact(entity.id(), field, budget)
        })
    }

    /// `ask` about field `index` of an `E` and the durable readings valid
    /// for this reader now.
    fn caused<E: WorthEntity, T>(
        &self,
        index: usize,
        project: &dyn Fn(TableId, SchemaAspectId) -> Option<FieldId>,
        ask: impl Fn(&ReadView, CausalField<'_, FieldId>) -> Result<T, worth_relational::Error>,
    ) -> Result<T, Error> {
        let pinned = self.pinned()?;
        let aspect = value_aspect(&pinned.core, E::ENTITY.table(), index)?;
        pinned.read(|view| {
            let memos = super::memo::trace::read(pinned, view)?;
            let field = CausalField::new(aspect, project).with_memos(memos);
            Ok(ask(view, field)?)
        })
    }
}
