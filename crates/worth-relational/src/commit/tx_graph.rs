//! A transaction's graph writes: relation edges, and entity deletion with
//! everything its delete rules take along.

use worth_id::EntityId;

use super::tx::Tx;
use crate::constraints::{all_edges, deletion_set, directory_key, locate, reclaim, Edge};
use crate::rows::{RowKey, Scope, PRESENCE};
use crate::Error;

impl Tx {
    /// Adds the edge `from -[relation]-> to` (and its reverse, for a
    /// symmetric relation).
    pub fn relate(&mut self, relation: u32, from: EntityId, to: EntityId) -> Result<(), Error> {
        let decl = self.schema.relation(relation)?;
        let symmetric = decl.symmetric;
        Edge {
            kind: relation,
            from,
            to,
        }
        .put(&mut self.rows)?;
        if symmetric {
            Edge {
                kind: relation,
                from: to,
                to: from,
            }
            .put(&mut self.rows)?;
        }
        Ok(())
    }

    pub fn unrelate(&mut self, relation: u32, from: EntityId, to: EntityId) -> Result<(), Error> {
        let symmetric = self.schema.relation(relation)?.symmetric;
        Edge {
            kind: relation,
            from,
            to,
        }
        .delete(&mut self.rows)?;
        if symmetric {
            Edge {
                kind: relation,
                from: to,
                to: from,
            }
            .delete(&mut self.rows)?;
        }
        Ok(())
    }

    /// The targets of `from`'s `relation` edges.
    pub fn targets(&mut self, relation: u32, from: EntityId) -> Result<Vec<EntityId>, Error> {
        crate::constraints::targets(&mut self.rows, from, relation)
    }

    /// Deletes `entity` with everything its delete rules take along; returns
    /// the deleted entities, `entity` first.
    pub fn delete(&mut self, entity: EntityId) -> Result<Vec<EntityId>, Error> {
        let doomed = deletion_set(&self.schema, &mut self.rows, entity)?;
        for member in &doomed {
            self.erase(*member)?;
        }
        Ok(doomed)
    }

    pub(super) fn erase(&mut self, entity: EntityId) -> Result<(), Error> {
        let Some(placement) = locate(&mut self.rows, entity)? else {
            return Ok(());
        };
        let mut aspects = Vec::new();
        self.rows.scan(
            &RowKey::entity_range(Scope::Branch, placement.cluster, entity),
            |key, fields| {
                aspects.push((*key, fields.clone()));
            },
        )?;
        for (key, before) in aspects {
            if key.aspect() != PRESENCE {
                reclaim(
                    &self.schema,
                    &mut self.rows,
                    entity,
                    placement,
                    key.aspect(),
                    (Some(&before), None),
                )?;
            }
            self.rows.delete(key)?;
        }
        let mut edges = Vec::new();
        for range in all_edges(entity) {
            self.rows.scan(&range, |key, _| {
                edges.extend(Edge::from_out_row(key).or_else(|| Edge::from_in_row(key)))
            })?;
        }
        for edge in edges {
            edge.delete(&mut self.rows)?;
        }
        self.rows.delete(directory_key(entity))
    }
}
