//! A transaction's graph writes: relation edges, and entity deletion with
//! everything its delete rules take along.

use worth_id::EntityId;

use super::tx::Tx;
use crate::constraints::{
    deletion_set, preview_sees, reclaim, sync_isolated_refs, sync_noncanonical,
};
use crate::naming::{NameHolder, RelationEdge};
use crate::rows::{directory_key, incident, locate, ClusterSpec, Edge, OnDelete, RowKey, PRESENCE};
use crate::Error;

/// Who wrote an edge half in a transaction: the action itself, relating,
/// unrelating or naming it, or only the erase of an endpoint. A half
/// the action wrote stays its own even if an erase removes it later.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EdgeOrigin {
    Authored,
    Cleanup,
}

impl From<RelationEdge> for Edge {
    fn from(holder: RelationEdge) -> Self {
        Self {
            kind: holder.relation(),
            from: holder.from(),
            to: holder.to(),
        }
    }
}

pub(super) fn authored_edge(
    edges: &mut std::collections::BTreeMap<RowKey, EdgeOrigin>,
    edge: Edge,
) {
    for key in edge.keys() {
        edges.insert(key, EdgeOrigin::Authored);
    }
}

impl Tx {
    /// Adds the edge `from -[relation]-> to` (and its reverse, for a
    /// symmetric relation). Refused for an identified relation, whose
    /// edges follow their rows.
    pub fn relate(&mut self, relation: u32, from: EntityId, to: EntityId) -> Result<(), Error> {
        let symmetric = self.unidentified(relation, from, "relating it directly")?;
        let edge = Edge {
            kind: relation,
            from,
            to,
        };
        edge.put(&mut self.rows)?;
        authored_edge(&mut self.edges, edge);
        if symmetric {
            let reverse = Edge {
                from: to,
                to: from,
                ..edge
            };
            reverse.put(&mut self.rows)?;
            authored_edge(&mut self.edges, reverse);
        }
        Ok(())
    }

    /// Removes the edge `from -[relation]-> to` (and its reverse, for a
    /// symmetric relation). Refused for an identified relation, whose
    /// edges follow their rows.
    pub fn unrelate(&mut self, relation: u32, from: EntityId, to: EntityId) -> Result<(), Error> {
        let symmetric = self.unidentified(relation, from, "unrelating it directly")?;
        let edge = Edge {
            kind: relation,
            from,
            to,
        };
        edge.delete(&mut self.rows)?;
        authored_edge(&mut self.edges, edge);
        self.orphan_edge(relation, from, to)?;
        if symmetric {
            let reverse = Edge {
                from: to,
                to: from,
                ..edge
            };
            reverse.delete(&mut self.rows)?;
            authored_edge(&mut self.edges, reverse);
            self.orphan_edge(relation, to, from)?;
        }
        Ok(())
    }

    /// Whether `relation` is symmetric; refused when it is identified.
    fn unidentified(
        &self,
        relation: u32,
        from: EntityId,
        what: &'static str,
    ) -> Result<bool, Error> {
        if self.schema.emitted_link(relation) {
            return Err(Error::Schema("only the producer may write an emitted link"));
        }
        let decl = self.schema.relation(relation)?;
        match decl.identified() {
            Some(_) => Err(Error::IdentifiedEdge { entity: from, what }),
            None => Ok(decl.symmetric()),
        }
    }

    /// Removes `edge`, both halves, and retires the name it held.
    pub(super) fn drop_edge(&mut self, edge: Edge) -> Result<(), Error> {
        self.orphan_edge(edge.kind, edge.from, edge.to)?;
        edge.delete(&mut self.rows)?;
        for key in edge.keys() {
            self.edges.entry(key).or_insert(EdgeOrigin::Cleanup);
        }
        Ok(())
    }

    /// Retires the name a removed edge held.
    fn orphan_edge(&mut self, relation: u32, from: EntityId, to: EntityId) -> Result<(), Error> {
        let edge = RelationEdge::new(relation, from, to);
        self.with_naming(|naming| naming.orphan(NameHolder::Relation(edge)))
    }

    /// The targets of `from`'s `relation` edges.
    pub fn targets(&mut self, relation: u32, from: EntityId) -> Result<Vec<EntityId>, Error> {
        self.follow_written_edges()?;
        crate::rows::targets(&mut self.rows, from, relation)
    }

    /// The complete set of authored entities and identified edge rows that
    /// deleting `entity` will erase via owned-child and `on_delete = cascade`
    /// rules, without mutating the transaction.
    pub fn deletion_closure(&mut self, entity: EntityId) -> Result<Vec<EntityId>, Error> {
        self.schema.require_authored(entity.table())?;
        self.follow_written_edges()?;
        let preview = self.previewer.as_ref();
        let mut doomed = deletion_set(&self.schema, &mut self.rows, entity, preview)?;
        let mut at = 0;
        while let Some(member) = doomed.get(at).copied() {
            for edge in incident(&mut self.rows, member)? {
                let identified = self.schema.relation(edge.kind).ok();
                let other = if edge.from == member {
                    edge.to
                } else {
                    edge.from
                };
                if identified.is_some_and(|decl| decl.identified().is_some())
                    && preview_sees(self.previewer.as_ref(), other)?
                    && let Some(row) = edge.row(&mut self.rows)?
                    && preview_sees(self.previewer.as_ref(), row)?
                    && !doomed.contains(&row)
                {
                    doomed.push(row);
                }
            }
            at += 1;
        }
        Ok(doomed)
    }

    /// Deletes `entity` with everything its delete rules take along, and
    /// the row each identified edge of a deleted entity follows; returns
    /// the deleted entities, `entity` first.
    pub fn delete(&mut self, entity: EntityId) -> Result<Vec<EntityId>, Error> {
        self.schema.require_authored(entity.table())?;
        self.follow_written_edges()?;
        let preview = self.previewer.as_ref();
        let mut doomed = deletion_set(&self.schema, &mut self.rows, entity, preview)?;
        for member in &doomed {
            self.schema.require_authored(member.table())?;
        }
        let mut at = 0;
        while let Some(member) = doomed.get(at).copied() {
            self.record_writer(member)?;
            for row in self.erase(member)? {
                self.schema.require_authored(row.table())?;
                if !doomed.contains(&row) {
                    doomed.push(row);
                }
            }
            at += 1;
        }
        Ok(doomed)
    }

    /// Erases `entity`; answers the rows its identified edges followed.
    /// An emitted row may return before the transaction settles, so only
    /// the links its producer gave it leave with it.
    pub(super) fn erase(&mut self, entity: EntityId) -> Result<Vec<EntityId>, Error> {
        let Some(placement) = locate(&mut self.rows, entity)? else {
            return Ok(Vec::new());
        };
        if self.schema.authored_witnesses(entity.table()) {
            self.forget_witnesses(entity)?;
        }
        // A deleted holder's name retires while the holder is still placed,
        // so the record keeps the scope it is disclosed by. An emitted row's
        // name waits for the subjects that may still split or merge it.
        let emitted = self.schema.emitted(entity.table());
        if !emitted {
            self.with_naming(|naming| naming.orphan(NameHolder::Entity(entity)))?;
        }
        for (key, before) in self.rows.entity_rows(entity, placement)? {
            authored(&key)?;
            self.note_endpoints(key.aspect());
            // Emitted claims move together from committed to final images.
            if key.aspect() != PRESENCE {
                sync_isolated_refs(
                    &self.schema,
                    &mut self.rows,
                    entity,
                    key.aspect(),
                    (Some(&before), None),
                )?;
                if !emitted {
                    reclaim(
                        &self.schema,
                        &mut self.rows,
                        entity,
                        placement,
                        key.aspect(),
                        (Some(&before), None),
                    )?;
                }
            }
            self.rows.delete(key)?;
        }
        let followed = self.unlink(entity, emitted)?;
        let directory = directory_key(entity);
        authored(&directory)?;
        sync_noncanonical(&self.schema, &mut self.rows, entity, Some(placement), None)?;
        self.rows.delete(directory)?;
        Ok(followed)
    }

    /// Drops the edges of `entity`, or only the `emitted` ones; answers the
    /// rows the identified ones followed.
    pub(super) fn unlink(
        &mut self,
        entity: EntityId,
        emitted: bool,
    ) -> Result<Vec<EntityId>, Error> {
        let mut followed = Vec::new();
        for edge in incident(&mut self.rows, entity)? {
            if emitted && !self.schema.emitted_link(edge.kind) {
                continue;
            }
            // The producer diff owns withdrawal. Erasing a target cannot
            // discard the evidence needed at the final claim boundary.
            if let Some(writer) = self.schema.link_emitter(edge.kind) {
                let (_, out) = self
                    .schema
                    .link_anchor(self.schema.relation(edge.kind)?, writer)?;
                let anchor = if out { edge.from } else { edge.to };
                if !crate::kernel::sweep_permits_unlink(false, entity == anchor) {
                    continue;
                }
            }
            // A record reference is an edge of no declared relation.
            let identified = self.schema.relation(edge.kind).ok();
            let Edge { from, to, .. } = edge;
            let other = if from == entity { to } else { from };
            if identified.is_some_and(|decl| decl.identified().is_some())
                && preview_sees(self.previewer.as_ref(), other)?
                && let Some(row) = edge.row(&mut self.rows)?
                && preview_sees(self.previewer.as_ref(), row)?
            {
                followed.push(row);
            }
            self.drop_edge(edge)?;
        }
        Ok(followed)
    }
}

/// Refuses to delete `key` as an entity's own row unless its cluster's
/// on-delete law says it is one: rows of a derived-cleanup cluster leave only
/// through their owner's cleanup, which retires or rebuilds what they index.
fn authored(key: &RowKey) -> Result<(), Error> {
    match ClusterSpec::of(key)?.on_delete {
        OnDelete::Authored => Ok(()),
        OnDelete::DerivedCleanup => Err(Error::Corrupt("an entity row in a cleanup cluster")),
    }
}

impl super::FieldWrites<'_> {
    pub fn create(
        &mut self,
        table: worth_id::TableId,
        scope: worth_id::ScopeKey,
    ) -> Result<EntityId, Error> {
        self.tx.create(table, crate::cluster_of(scope), scope)
    }
    pub fn create_owner(
        &mut self,
        table: worth_id::TableId,
        scope: worth_id::ScopeKey,
    ) -> Result<EntityId, Error> {
        self.tx.create_owner(table, scope)
    }
    pub fn create_child(
        &mut self,
        table: worth_id::TableId,
        owner: EntityId,
    ) -> Result<EntityId, Error> {
        self.tx.create_child(table, owner)
    }
    pub fn insert_child(
        &mut self,
        table: worth_id::TableId,
        owner: EntityId,
        key: &[u8],
    ) -> Result<EntityId, Error> {
        self.tx.insert_child(table, owner, key)
    }
    pub fn insert_keyed(
        &mut self,
        table: worth_id::TableId,
        scope: worth_id::ScopeKey,
        key: &[u8],
    ) -> Result<EntityId, Error> {
        self.tx.insert_keyed(table, scope, key)
    }
    pub fn insert(&mut self, principal: EntityId, scope: worth_id::ScopeKey) -> Result<(), Error> {
        self.tx.insert(principal, crate::cluster_of(scope), scope)
    }
    pub fn relate(&mut self, kind: u32, from: EntityId, to: EntityId) -> Result<(), Error> {
        self.tx.relate(kind, from, to)
    }
    pub fn unrelate(&mut self, kind: u32, from: EntityId, to: EntityId) -> Result<(), Error> {
        self.tx.unrelate(kind, from, to)
    }
    pub fn delete(&mut self, entity: EntityId) -> Result<(), Error> {
        self.tx.delete(entity).map(drop)
    }
    pub fn deletion_closure(&mut self, entity: EntityId) -> Result<Vec<EntityId>, Error> {
        self.tx.deletion_closure(entity)
    }
}

impl Tx {
    /// A bound edge has one vote, the source field. Use the ordinary
    /// graph write path so removed targets also join seal authorization.
    pub(super) fn follow_bound_field(
        &mut self,
        from: EntityId,
        aspect: worth_id::SchemaAspectId,
        after: Option<&crate::StoredCell>,
    ) -> Result<(), Error> {
        let Some(&(kind, _, _)) = self
            .schema
            .links(from.table())
            .iter()
            .find(|(_, field, _)| *field == aspect)
        else {
            return Ok(());
        };
        let wanted = after.and_then(crate::rows::named);
        let old = crate::rows::targets(&mut self.rows, from, kind)?;
        for &to in &old {
            if Some(to) != wanted {
                self.unrelate(kind, from, to)?;
            }
        }
        if let Some(to) = wanted
            && !old.contains(&to)
        {
            self.relate(kind, from, to)?;
        }
        Ok(())
    }

    pub(super) fn follow_landed_links(
        &mut self,
        writes: &[(RowKey, Option<crate::StoredCell>)],
    ) -> Result<(), Error> {
        if !self.schema.has_links() {
            return Ok(());
        }
        let mut touched = std::collections::BTreeSet::new();
        for (key, _) in writes {
            if key.bundled() || *key == directory_key(key.entity()) {
                let id = key.entity();
                if !self.schema.emitted(id.table()) && !self.schema.links(id.table()).is_empty() {
                    touched.insert(id);
                }
            }
        }
        let schema = self.schema.clone();
        for id in touched {
            let place = locate(&mut self.rows, id)?;
            for &(_, aspect, _) in schema.links(id.table()) {
                let field = match place {
                    Some(at) => self.rows.get(&crate::rows::aspect_key(at, id, aspect))?,
                    None => None,
                };
                self.follow_bound_field(id, aspect, field.as_ref())?;
            }
        }
        Ok(())
    }
}
