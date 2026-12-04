//! Share exact inverse membership across all scopes of one program's loan.
use super::*;
use crate::contracts::derived_relation::definition::DerivedRelationHandle;
use crate::contracts::derived_relation::read_shape::DerivedRelationReadShape;
use crate::derived_relation::proof::PreparedDerivedRelationRead;
use std::{
    cell::RefCell,
    collections::{btree_map::Entry, BTreeMap},
};

/// Created per program and per immutable loan side. A row's proof owns its
/// original dependency support and payer. It cannot outlive its admission
/// as a usable proof in a later observation.
#[derive(Default)]
pub(in crate::internal_port::validation::candidate_source) struct InverseMembershipReads(
    RefCell<BTreeMap<EntityId, PreparedDerivedRelationRead>>,
);
impl InverseMembershipReads {
    pub(super) fn prepare(
        &self,
        relations: &StructuralRelationView<'_>,
        path: &DerivedRelationHandle,
        row: EntityId,
    ) -> Result<PreparedDerivedRelationRead, Denial> {
        let budget = relations.read_budget();
        let mut reads = self.0.borrow_mut();
        let levels = u64::from(usize::BITS - reads.len().max(1).leading_zeros());
        budget.checkpoint(levels + 1).map_err(Denial::Structural)?;
        match reads.entry(row) {
            Entry::Occupied(entry) => Ok(entry.get().clone()),
            Entry::Vacant(entry) => {
                let read = relations.prepare_derived_source(
                    path,
                    row,
                    DerivedRelationReadShape::Adjacency { reverse: true },
                )?;
                budget
                    .claim_retained(
                        (size_of::<(EntityId, PreparedDerivedRelationRead)>()
                            + 4 * size_of::<usize>()) as u64,
                    )
                    .map_err(Denial::Structural)?;
                Ok(entry.insert(read).clone())
            }
        }
    }
}
