//! Creating the rows of a co-disclosure class where its placement laws put
//! them: an owner row alone in a cluster derived from its own identity,
//! and a child row in its owner's cluster and scope, pointing at it
//! through the class's `via`. A placer that creates class rows only here
//! never meets the laws' refusals. A keyed row is placed by the same laws
//! from its key alone, so every branch placing one key places one row.

use worth_id::{usize_to_u64, Derivation, Domain, EntityId, ScopeKey, TableId};
use worth_value::GraphBreach;

use super::authorized::admit_scope_write;
use super::Tx;
use crate::rows::{
    cluster_of, directory_key, in_range, locate, require, sources, RESERVED_CLUSTERS,
};
use crate::Error;

/// The cluster owner row `entity` is created in: derived from its identity
/// alone, in the upper half of the application clusters, where no
/// [`cluster_of`](crate::cluster_of) of a scope below 2^62 lands. Two
/// owners meeting in one cluster are refused by the class laws, never
/// disclosed together.
fn owner_cluster(entity: EntityId) -> u64 {
    let word = Derivation::new(Domain::OwnerCluster)
        .fixed(&entity.to_le_bytes())
        .word();
    let half = RESERVED_CLUSTERS / 2;
    half + word % half
}

const MAX_CLASS_MOVE_CHILDREN: u64 = 512;

impl Tx {
    /// Bound all incoming class relations together before staging any writes.
    pub(super) fn move_members(
        &mut self,
        entity: EntityId,
        moving: bool,
    ) -> Result<Vec<EntityId>, Error> {
        let classes = self.schema.classes();
        if classes.child(entity.table()).is_some() {
            return Err(Error::Law {
                law: GraphBreach::CrossContext,
                entity,
            });
        }
        if !moving {
            return Ok(Vec::new());
        }
        let mut members = vec![entity];
        for via in classes.vias_into(entity.table()) {
            let count = self.rows.count(&in_range(entity, via))?;
            if count > MAX_CLASS_MOVE_CHILDREN - usize_to_u64(members.len() - 1) {
                return Err(Error::Law {
                    law: GraphBreach::Cardinality,
                    entity,
                });
            }
            members.extend(sources(&mut self.rows, entity, via)?);
        }
        Ok(members)
    }

    /// Creates a row of `table`, the owner table of a co-disclosure class,
    /// in `scope`, in the cluster [`owner_cluster`] derives for it.
    pub fn create_owner(&mut self, table: TableId, scope: ScopeKey) -> Result<EntityId, Error> {
        let classes = self.schema.classes();
        if classes.class_of(table) != Some(table) {
            return Err(Error::Schema(
                "a row created as an owner is of a table some class is disclosed with",
            ));
        }
        let entity = self.mint(table, scope);
        self.insert(entity, owner_cluster(entity), scope)?;
        Ok(entity)
    }

    /// Inserts the row of `table` that `key` names in `scope`
    /// ([`EntityId::keyed`]): in the scope's cluster, or an owner table's
    /// in the one its identity derives, so branches inserting one key
    /// place one row alike and merge it as one. The actor's right to write
    /// the scope is admitted before the key is probed, judged on the scope
    /// alone and never on a row the key may name already: a writer refused
    /// the scope learns nothing of what it holds. A row the
    /// key already names refuses as a uniqueness breach where the writer
    /// sees it or no audience writes, and as [`Error::UnknownEntity`]
    /// where the writer does not see it, naming
    /// only the id the writer derived. A child table's rows are placed by
    /// their owner. Use `insert_class_child_keyed` for owner-relative keys.
    pub fn insert_keyed(
        &mut self,
        table: TableId,
        scope: ScopeKey,
        key: &[u8],
    ) -> Result<EntityId, Error> {
        let entity = EntityId::keyed(table, scope, key);
        let cluster = match (
            self.schema.disclosure_owner_table(table),
            self.schema.in_disclosure_class(table),
        ) {
            (true, _) => owner_cluster(entity),
            (false, true) => {
                return Err(Error::Schema(
                    "a co-disclosed row needs an owner-relative key",
                ))
            }
            (false, false) => cluster_of(scope),
        };
        self.schema.require_authored(table)?;
        if let Some(actor) = self.authority.write_actor() {
            admit_scope_write(self, actor, scope)?;
        }
        if locate(&mut self.rows, entity)?.is_some() {
            let audience = self.authority.disclosure_audience().is_some();
            let committed = self.rows.get_committed(&directory_key(entity))?.is_some();
            let hidden = audience && committed && !self.field_reader()?.visible(entity)?;
            return Err(if hidden {
                Error::UnknownEntity(entity)
            } else {
                Error::Law {
                    law: GraphBreach::Uniqueness,
                    entity,
                }
            });
        }
        self.insert(entity, cluster, scope)?;
        Ok(entity)
    }

    /// Creates a row of child table `table` disclosed with `owner`: in its
    /// owner's cluster and scope, pointing at it through the class's `via`.
    pub fn create_child(&mut self, table: TableId, owner: EntityId) -> Result<EntityId, Error> {
        self.place_child(table, owner, None)
    }

    /// Names an occurrence by the complete owner handle, independent of scope moves.
    pub fn insert_class_child_keyed(
        &mut self,
        table: TableId,
        owner: EntityId,
        key: &[u8],
    ) -> Result<EntityId, Error> {
        self.place_child(table, owner, Some(key))
    }

    /// The shared address for insertion and disclosed lookup.
    pub fn class_child_id(table: TableId, owner: EntityId, key: &[u8]) -> EntityId {
        let slot = Derivation::new(Domain::KeyedClassChild)
            .fixed(&table.get().to_le_bytes())
            .fixed(&owner.to_le_bytes())
            .framed(key)
            .slot();
        EntityId::new(table, slot, 0)
    }

    fn place_child(
        &mut self,
        table: TableId,
        owner: EntityId,
        key: Option<&[u8]>,
    ) -> Result<EntityId, Error> {
        let class =
            (self.schema.classes().child(table)).filter(|class| class.owner == owner.table());
        let Some(class) = class else {
            return Err(Error::Schema(
                "a row created as a child is of a table disclosed with its owner's table",
            ));
        };
        let placement = require(&mut self.rows, owner)?;
        let entity = match key {
            Some(key) => Self::class_child_id(table, owner, key),
            None => self.mint(table, placement.scope),
        };
        self.insert(entity, placement.cluster, placement.scope)?;
        self.relate(class.via, entity, owner)?;
        Ok(entity)
    }
}
