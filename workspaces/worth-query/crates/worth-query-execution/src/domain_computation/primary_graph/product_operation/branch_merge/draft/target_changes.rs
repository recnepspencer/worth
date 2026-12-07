//! Compare the target with the same synthesized records used by settlement.
use super::*;
use crate::domain_computation::primary_graph::product_operation::branch_merge::diff::DiffBasis;

impl DraftBasis<'_> {
    pub(super) fn changes_from_virtual_base(
        &self,
        sides: &OpenedSides<'_, '_>,
        touched: &TouchedRecords,
        naming: &NamingDraft,
    ) -> Result<Option<Vec<WorthQuerySemanticChange>>, Denial> {
        if !self.target_changes || self.regions.virtual_base().is_none() {
            return Ok(None);
        }
        let diff = DiffBasis {
            runtime: self.runtime,
            execution: self.execution,
            layout: self.layout,
            shown: self.shown,
            elevation: self.elevation,
            fresh: self.fresh,
        };
        let mut changes = Vec::new();
        for id in sides.subjects(touched) {
            let named = naming.holds_shared_birth(LineageRecordTarget::Entity(id));
            let entity = sides.entity_sides(id, named)?;
            let Some(before) = agreed(entity.comparison_bases()) else {
                return Ok(None);
            };
            diff.entity(&mut changes, before, entity.target);
        }
        for &id in &touched.relations {
            let relation = sides.relation_sides(id)?;
            let Some(before) = agreed(relation.comparison_bases()) else {
                return Ok(None);
            };
            diff.relation_from(
                &mut changes,
                |end| sides.any_entity(end),
                (before, relation.target),
            )?;
        }
        Ok(Some(changes))
    }
}

fn agreed<R: Clone + Eq>(bases: &[Option<R>]) -> Option<Option<R>> {
    let (first, rest) = bases.split_first()?;
    if rest.iter().all(|base| base == first) {
        Some(first.clone())
    } else {
        None
    }
}
