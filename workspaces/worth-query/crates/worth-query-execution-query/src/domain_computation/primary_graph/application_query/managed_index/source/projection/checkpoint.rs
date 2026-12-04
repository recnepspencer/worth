//! Reconstruct installed inline slots and exact dependency keys from the admitted image.
use super::*;
use worth_relational::facade::runtime::{
    ManagedIndexCheckpointInlineRow, ManagedIndexSourcePreparationDenial,
};

impl Entry {
    pub(in super::super) fn readmit_inline(
        execution: &ExecutionRequest<'_, '_>,
        program: &ManagedIndexSourceProgram,
        graph: &WorthQueryInstalledGraphReadContract,
        occurrence: ManagedIndexSourceOccurrence,
        values: &ManagedIndexCheckpointInlineRow,
    ) -> Result<Self, MaterialDenial> {
        let entity = occurrence.entity();
        if entity != values.entity || !program.projection_routes().is_empty() {
            return Err(ManagedIndexSourcePreparationDenial::ForeignSource.into());
        }
        let allocation = SourceFactsAllocation::open(execution)?;
        let mut dependencies = BTreeSet::new();
        let mut fields = Vec::new();
        allocation.claim_slice::<Field>(execution, values.fields.len())?;
        dependencies.insert(ViewDependency::Entity(entity));
        for field in program.fields() {
            dependencies.insert(ViewDependency::Field(entity, field.locator.clone()));
        }
        allocation.claim_tree::<ViewDependency>(execution, dependencies.len())?;
        for dependency in &dependencies {
            allocation.claim(execution, dependency.retained_bytes() as u64)?;
        }
        for (path, value) in &values.fields {
            let projection = graph
                .projections()
                .iter()
                .find(|projection| {
                    projection.parent_path() == "root" && projection.result_path() == path
                })
                .ok_or(ManagedIndexSourcePreparationDenial::ForeignSource)?;
            allocation.claim(execution, value.owned_allocation_capacity_bytes() as u64)?;
            fields.push(
                Field::source(projection, value.clone(), None)
                    .map_err(ManagedIndexSourcePreparationDenial::Content)?,
            );
        }
        allocation.claim_slice::<Row>(execution, 1)?;
        let row = Row::new(entity, None, true, fields, Vec::new());
        Ok(Self {
            occurrence,
            row: WorkingTree::new(vec![row])
                .into_disclosed(&WorthQueryApplicationQueryGovernance::Public),
            dependencies,
            content: std::sync::OnceLock::new(),
            comparison_depth: 2,
            _allocation: allocation,
        })
    }
}
