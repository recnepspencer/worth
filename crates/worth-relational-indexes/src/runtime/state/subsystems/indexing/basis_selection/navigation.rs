//! The scoped generation bindings that a navigation must reissue.
use super::{DerivedIndexGeneration, PreparedIndexBasisSelection};

impl PreparedIndexBasisSelection {
    /// Return the total binding count with the carried scoped generations.
    /// Global generations already apply on the destination reference.
    pub(crate) fn foreign_scoped_generations(
        &self,
    ) -> (usize, impl Iterator<Item = &DerivedIndexGeneration>) {
        let bindings = &self.state.exact.generations;
        let foreign = bindings.values().filter_map(|generation| {
            (generation.source_branch_id != self.branch
                && !self.globals.contains(&generation.index_id))
            .then_some(generation.as_ref())
        });
        (bindings.len(), foreign)
    }
}
