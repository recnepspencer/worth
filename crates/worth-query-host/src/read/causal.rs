//! Typed causal inspection on one freshly fenced view of the pin.

use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::{
    lowering::FieldId, Declares, Entity, EntityRef, FieldRef, FieldType, WorthEntity,
};
use worth_relational::{
    CausalBudget, CausalField, DerivedCauseTree, EntityLineage, ImpactReport, MemoQuery,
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
    #[inline]
    pub fn lineage_of<E: WorthEntity>(
        &self,
        entity: EntityRef<E>,
    ) -> Result<Option<EntityLineage<EntityRef<E>>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.lineage_of::<E>(entity)
    }

    /// The declared fields a derived or evaluated value depends on.
    #[inline]
    pub fn why_derived<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<Option<DerivedCauseTree<FieldId>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.why_derived::<E, T, I>(entity, field, budget)
    }

    /// Disclosed downstream fields and the static rules reading them or
    /// the requested field.
    #[inline]
    pub fn impact<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<ImpactReport<FieldId>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.impact::<E, T, I>(entity, field, budget)
    }

    /// One report per seed, including duplicates, in caller order. Each
    /// seed has its own budget, as in a single call to [Self::impact].
    #[inline]
    pub fn impact_many(
        &self,
        seeds: &[(worth_id::EntityId, FieldId)],
        budget: CausalBudget,
    ) -> Result<Vec<ImpactReport<FieldId>>, Error> {
        self.inner.impact_many(seeds, budget)
    }
}

impl crate::read::PinnedCore {
    pub(super) fn lineage_of<E: WorthEntity>(
        &self,
        entity: EntityRef<E>,
    ) -> Result<Option<EntityLineage<EntityRef<E>>>, Error> {
        let lineage = self
            .pinned()?
            .read(|view| Ok(view.lineage_of(entity.id())?))?;
        Ok(lineage.map(|lineage| lineage.of(entity)))
    }

    pub(super) fn why_derived<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<Option<DerivedCauseTree<FieldId>>, Error> {
        let core = &self.pinned()?.core;
        // Admission follows stored formula text to rule out cycles.
        // Only reads of evaluated values are edges of the value chain.
        let project = |table, aspect| {
            let field = field_of(core, table, aspect)?;
            (value_aspect(core, table, field.index()).ok()? == aspect).then_some(field)
        };
        let pinned = self.pinned()?;
        let index = field.index();
        let aspect = value_aspect(core, entity.id().table(), index)?;
        pinned.read(|view| {
            let query = MemoQuery::Explain(entity.id(), index);
            let memos = super::memo::trace::read(pinned, view, query)?;
            let field = CausalField::new(aspect, &project).with_memos(memos);
            Ok(view.why_derived(entity.id(), field, budget)?)
        })
    }

    pub(super) fn impact<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<ImpactReport<FieldId>, Error> {
        self.impact_many(&[(entity.id(), field.id())], budget)?
            .pop()
            .ok_or_else(|| worth_relational::Error::Corrupt("missing impact").into())
    }

    pub(super) fn impact_many(
        &self,
        seeds: &[(worth_id::EntityId, FieldId)],
        budget: CausalBudget,
    ) -> Result<Vec<ImpactReport<FieldId>>, Error> {
        let pinned = self.pinned()?;
        let core = &pinned.core;
        let project = |table, aspect| field_of(core, table, aspect);
        let seeds = seeds
            .iter()
            .map(|&(id, field)| {
                let aspect = value_aspect(core, id.table(), field.index())?;
                if project(id.table(), aspect) != Some(field) {
                    return Err(Error::unsupported(
                        field.row(),
                        "field does not belong to seed table",
                    ));
                }
                Ok((id, aspect))
            })
            .collect::<Result<Vec<_>, Error>>()?;
        pinned.read(|view| {
            view.impact_many(&seeds, budget, &project, |sources| {
                super::memo::trace::read(pinned, view, MemoQuery::Impact(sources))
            })
        })
    }
}
