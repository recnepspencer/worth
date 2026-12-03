//! A checkpoint carries derived index state only for the branches it issues.
//!
//! Reopen admits a branch-scoped generation and an exact-root selection only
//! against an issued branch (`admission::validate_checkpoint_generation` and
//! `HistorySubsystem::validate_recovered_scoped_index_basis`). A deleted
//! branch's scoped cache is rebuildable, so the writer omits it rather than
//! write an image its own reader must refuse.
use std::sync::Arc;

use super::super::definition_catalog::IndexDefinitionCatalog;
use super::super::IndexingState;
use crate::contracts::history::data::coordinates::BranchId;
use crate::contracts::indexes::data::basis_checkpoint::IndexBasisCheckpoint;
use worth_relational_branch::internal_port::indexes::data::DerivedIndexGeneration;

/// The writer's mirror of reopen admission over one checkpoint's branch roster.
pub struct IssuedBranchCarriage<'a> {
    definitions: &'a IndexDefinitionCatalog,
    issued: &'a dyn Fn(&BranchId) -> bool,
}

impl<'a> IssuedBranchCarriage<'a> {
    /// `issued` answers for exactly the branch cells the checkpoint writes.
    pub fn new(
        definitions: &'a IndexDefinitionCatalog,
        issued: &'a dyn Fn(&BranchId) -> bool,
    ) -> Self {
        Self {
            definitions,
            issued,
        }
    }

    /// A global generation names no branch authority. A branch-scoped one is
    /// carried only while the branch that authored it is issued. A generation
    /// without a definition is left to admission, which refuses it.
    pub fn carries_generation(&self, generation: &DerivedIndexGeneration) -> bool {
        let scoped = self
            .definitions
            .definitions
            .get(&generation.index_id)
            .is_some_and(|definition| definition.branch_scoped);
        !scoped || (self.issued)(&generation.source_branch_id)
    }

    /// A selection is carried for an issued branch whose every binding is
    /// carried. An issued descendant and scope can stay connected through a
    /// retired intermediate fork recorded in the checkpoint manifest. If the
    /// scope itself is deleted, omit the selection with its generation.
    /// `roster` ascends by `(index, generation)`; a binding it lacks is left
    /// to the writer's roster requirement.
    pub fn carries_basis(
        &self,
        basis: &IndexBasisCheckpoint,
        roster: &[Arc<DerivedIndexGeneration>],
    ) -> bool {
        (self.issued)(&basis.branch)
            && basis.bindings.iter().all(|(index, generation)| {
                roster
                    .binary_search_by_key(&(*index, *generation), |row| {
                        (row.index_id, row.generation_id)
                    })
                    .map_or(true, |position| self.carries_generation(&roster[position]))
            })
    }

    /// Keep exactly the carried generations and selections. `generations`
    /// must ascend by `(index, generation)` so selections resolve against it.
    pub fn retain(
        &self,
        generations: &mut Vec<Arc<DerivedIndexGeneration>>,
        bases: &mut Vec<IndexBasisCheckpoint>,
    ) {
        bases.retain(|basis| self.carries_basis(basis, generations));
        generations.retain(|generation| self.carries_generation(generation));
    }
}

impl IndexingState {
    /// The carriage rule over this state's installed definitions.
    pub fn issued_branch_carriage<'a>(
        &'a self,
        issued: &'a dyn Fn(&BranchId) -> bool,
    ) -> IssuedBranchCarriage<'a> {
        IssuedBranchCarriage::new(&self.catalog, issued)
    }
}

#[cfg(test)]
pub mod tests;
